use crate::{Error, ErrorKind, Result, ioctl, read_overlapped, wide};
use std::{
    collections::VecDeque,
    mem::zeroed,
    ptr::{null, null_mut},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{IO::*, Threading::*},
};

const DEVICE_PATH: &str = r"\\.\com-virtual";
const ABI_VERSION: u16 = 1;
const FRAME_MAGIC: u32 = 0x5452_5643;
const FRAME_HEADER_SIZE: usize = 40;
const MAX_PORTS: usize = 256;
const DEVICE_TYPE: u32 = 0x8338;
const FILE_READ_DATA: u32 = 1;
const FILE_WRITE_DATA: u32 = 2;
const ERROR_SHARING_VIOLATION_CODE: u32 = 32;

const fn ctl_code(function: u32, access: u32) -> u32 {
    (DEVICE_TYPE << 16) | (access << 14) | (function << 2)
}

const IOCTL_GET_VERSION: u32 = ctl_code(0x800, FILE_READ_DATA);
const IOCTL_CLAIM_DATA_CHANNEL: u32 = ctl_code(0x801, FILE_READ_DATA | FILE_WRITE_DATA);
const IOCTL_ADD_PORT: u32 = ctl_code(0x802, FILE_WRITE_DATA);
const IOCTL_REMOVE_PORT: u32 = ctl_code(0x803, FILE_WRITE_DATA);
const IOCTL_QUERY_PORTS: u32 = ctl_code(0x804, FILE_READ_DATA);

static NEXT_WRITE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualDriverVersion {
    pub abi_version: u16,
    pub frame_header_size: u16,
    pub max_ports: u32,
    pub max_frame_payload: u32,
    pub outbound_slot_count: u32,
    pub port_rx_capacity: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VirtualPortState {
    Empty,
    Creating,
    Ready,
    Removing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualPortInfo {
    pub port: u16,
    pub state: VirtualPortState,
    pub is_open: bool,
    pub rx_queued: u32,
    pub tx_queued: u32,
    pub instance_id: u64,
}

impl VirtualPortInfo {
    pub fn name(&self) -> String {
        format!("COM{}", self.port)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualFrameFlags(u32);

impl VirtualFrameFlags {
    pub const BEGIN: Self = Self(1);
    pub const CONTINUE: Self = Self(2);
    pub const END: Self = Self(4);

    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualFrame {
    pub sequence: u64,
    pub write_id: u64,
    pub port: u16,
    pub flags: VirtualFrameFlags,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualMessage {
    pub write_id: u64,
    pub port: u16,
    pub first_sequence: u64,
    pub last_sequence: u64,
    pub payload: Vec<u8>,
}

pub struct VirtualPorts {
    handle: HANDLE,
    version: VirtualDriverVersion,
    read_buffer_size: usize,
}

unsafe impl Send for VirtualPorts {}
unsafe impl Sync for VirtualPorts {}

impl VirtualPorts {
    pub(crate) fn open(read_buffer_size: usize) -> Result<Self> {
        let handle = open_handle()?;
        let version = match query_version(handle) {
            Ok(value) => value,
            Err(error) => {
                unsafe { CloseHandle(handle) };
                return Err(error);
            }
        };
        if version.abi_version != ABI_VERSION
            || version.frame_header_size as usize != FRAME_HEADER_SIZE
            || version.max_ports == 0
            || version.max_ports as usize > MAX_PORTS
            || version.max_frame_payload == 0
            || version.outbound_slot_count == 0
        {
            unsafe { CloseHandle(handle) };
            return Err(Error::new(
                ErrorKind::AbiMismatch,
                format!(
                    "com-virtual ABI {}/{} is incompatible",
                    version.abi_version, version.frame_header_size
                ),
            ));
        }
        let minimum = align8(FRAME_HEADER_SIZE + version.max_frame_payload as usize);
        if read_buffer_size < minimum {
            unsafe { CloseHandle(handle) };
            return Err(Error::new(
                ErrorKind::Protocol,
                format!("virtual_read_buffer_size must be at least {minimum} bytes"),
            ));
        }
        Ok(Self {
            handle,
            version,
            read_buffer_size,
        })
    }

    pub fn version(&self) -> VirtualDriverVersion {
        self.version
    }

    pub fn create_port(&self, requested: Option<u16>) -> Result<VirtualPortInfo> {
        let port = requested.map(validate_port).transpose()?.unwrap_or(0);
        let mut input = [0u8; 4];
        input[..2].copy_from_slice(&port.to_le_bytes());
        let mut output = [0u8; 16];
        ioctl(self.handle, IOCTL_ADD_PORT, Some(&input), Some(&mut output))?;
        Ok(VirtualPortInfo {
            port: u16::from_le_bytes(output[0..2].try_into().unwrap()),
            state: parse_state(output[2])?,
            is_open: false,
            rx_queued: 0,
            tx_queued: 0,
            instance_id: u64::from_le_bytes(output[8..16].try_into().unwrap()),
        })
    }

    pub fn remove_port(&self, port: u16) -> Result<()> {
        let mut input = [0u8; 4];
        input[..2].copy_from_slice(&validate_port(port)?.to_le_bytes());
        ioctl(self.handle, IOCTL_REMOVE_PORT, Some(&input), None)
    }

    pub fn query_ports(&self) -> Result<Vec<VirtualPortInfo>> {
        let mut output = vec![0u8; 8 + MAX_PORTS * 24];
        ioctl(self.handle, IOCTL_QUERY_PORTS, None, Some(&mut output))?;
        let count = u32::from_le_bytes(output[0..4].try_into().unwrap()) as usize;
        if count > MAX_PORTS {
            return Err(protocol("invalid virtual port count"));
        }
        let mut ports = Vec::with_capacity(count);
        for index in 0..count {
            let item = &output[8 + index * 24..8 + (index + 1) * 24];
            ports.push(VirtualPortInfo {
                port: u16::from_le_bytes(item[0..2].try_into().unwrap()),
                state: parse_state(item[2])?,
                is_open: item[3] != 0,
                rx_queued: u32::from_le_bytes(item[4..8].try_into().unwrap()),
                tx_queued: u32::from_le_bytes(item[8..12].try_into().unwrap()),
                instance_id: u64::from_le_bytes(item[16..24].try_into().unwrap()),
            });
        }
        Ok(ports)
    }

    pub fn open_frame_channel(&self) -> Result<FrameChannel> {
        Ok(FrameChannel {
            core: DataChannel::open(self.version, self.read_buffer_size)?,
        })
    }

    pub fn open_message_channel(&self) -> Result<MessageChannel> {
        Ok(MessageChannel {
            core: DataChannel::open(self.version, self.read_buffer_size)?,
        })
    }
}

impl Drop for VirtualPorts {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

pub struct FrameChannel {
    core: DataChannel,
}

impl FrameChannel {
    pub fn read_frame(&self) -> Result<VirtualFrame> {
        self.core.read_frame(None, None)
    }

    pub fn read_frame_timeout(&self, timeout: Duration) -> Result<VirtualFrame> {
        self.core.read_frame(Some(timeout), None)
    }

    pub fn read_frame_cancellable(
        &self,
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Result<VirtualFrame> {
        self.core.read_frame(timeout, Some(cancelled))
    }

    pub fn write(&self, port: u16, payload: &[u8]) -> Result<()> {
        self.core.write(port, payload, None, None)
    }

    pub fn write_timeout(&self, port: u16, payload: &[u8], timeout: Duration) -> Result<()> {
        self.core.write(port, payload, Some(timeout), None)
    }

    pub fn write_cancellable(
        &self,
        port: u16,
        payload: &[u8],
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Result<()> {
        self.core.write(port, payload, timeout, Some(cancelled))
    }
}

pub struct MessageChannel {
    core: DataChannel,
}

impl MessageChannel {
    pub fn read_message(&self) -> Result<VirtualMessage> {
        self.read_message_with(None, None)
    }

    pub fn read_message_timeout(&self, timeout: Duration) -> Result<VirtualMessage> {
        self.read_message_with(Some(timeout), None)
    }

    pub fn read_message_cancellable(
        &self,
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Result<VirtualMessage> {
        self.read_message_with(timeout, Some(cancelled))
    }

    pub fn write(&self, port: u16, payload: &[u8]) -> Result<()> {
        self.core.write(port, payload, None, None)
    }

    pub fn write_timeout(&self, port: u16, payload: &[u8], timeout: Duration) -> Result<()> {
        self.core.write(port, payload, Some(timeout), None)
    }

    pub fn write_cancellable(
        &self,
        port: u16,
        payload: &[u8],
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Result<()> {
        self.core.write(port, payload, timeout, Some(cancelled))
    }

    fn read_message_with(
        &self,
        timeout: Option<Duration>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<VirtualMessage> {
        let started = Instant::now();
        let mut frames = vec![self.core.read_frame(timeout, cancelled)?];
        let maximum = self.core.version.max_frame_payload as usize
            * self.core.version.outbound_slot_count as usize;
        let mut payload_size = frames[0].payload.len();
        while !frames
            .last()
            .unwrap()
            .flags
            .contains(VirtualFrameFlags::END)
        {
            if frames.len() >= self.core.version.outbound_slot_count as usize {
                return Err(protocol("virtual message exceeds driver frame capacity"));
            }
            let remaining = timeout.map(|limit| limit.saturating_sub(started.elapsed()));
            let frame = self.core.read_frame(remaining, cancelled)?;
            payload_size += frame.payload.len();
            if payload_size > maximum {
                return Err(protocol("virtual message exceeds driver byte capacity"));
            }
            frames.push(frame);
        }
        reassemble(&frames, self.core.version)
    }
}

struct DataChannel {
    handle: HANDLE,
    version: VirtualDriverVersion,
    read_buffer_size: usize,
    pending: Mutex<VecDeque<VirtualFrame>>,
    write_lock: Mutex<()>,
}

unsafe impl Send for DataChannel {}
unsafe impl Sync for DataChannel {}

impl DataChannel {
    fn open(version: VirtualDriverVersion, read_buffer_size: usize) -> Result<Self> {
        let handle = open_handle()?;
        if let Err(error) = ioctl(handle, IOCTL_CLAIM_DATA_CHANNEL, None, None) {
            unsafe { CloseHandle(handle) };
            if error.win32_code() == Some(ERROR_SHARING_VIOLATION_CODE) {
                return Err(Error::new(
                    ErrorKind::DataChannelInUse,
                    "the com-virtual data channel is already owned",
                ));
            }
            return Err(error);
        }
        Ok(Self {
            handle,
            version,
            read_buffer_size,
            pending: Mutex::new(VecDeque::new()),
            write_lock: Mutex::new(()),
        })
    }

    fn read_frame(
        &self,
        timeout: Option<Duration>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<VirtualFrame> {
        if let Some(frame) = self.pending.lock().unwrap().pop_front() {
            return Ok(frame);
        }
        let mut buffer = vec![0u8; self.read_buffer_size];
        let read = read_overlapped(self.handle, &mut buffer, timeout, cancelled)?;
        let mut frames = parse_frames(&buffer[..read], self.version)?;
        let first = frames
            .pop_front()
            .ok_or_else(|| protocol("com-virtual returned no frame"))?;
        self.pending.lock().unwrap().append(&mut frames);
        Ok(first)
    }

    fn write(
        &self,
        port: u16,
        payload: &[u8],
        timeout: Option<Duration>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<()> {
        let port = validate_port(port)?;
        let _guard = self.write_lock.lock().unwrap();
        let write_id = NEXT_WRITE_ID.fetch_add(1, Ordering::Relaxed) + 1;
        let records = build_records(
            port,
            write_id,
            payload,
            self.version.max_frame_payload as usize,
        );
        let started = Instant::now();
        for record in records {
            let remaining = timeout.map(|limit| limit.saturating_sub(started.elapsed()));
            write_overlapped(self.handle, &record, remaining, cancelled)?;
        }
        Ok(())
    }
}

impl Drop for DataChannel {
    fn drop(&mut self) {
        unsafe {
            CancelIoEx(self.handle, null());
            CloseHandle(self.handle);
        }
    }
}

fn open_handle() -> Result<HANDLE> {
    let path = wide(DEVICE_PATH);
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        Err(Error::last(
            ErrorKind::DeviceOpenFailed,
            "CreateFileW(\\\\.\\com-virtual)",
        ))
    } else {
        Ok(handle)
    }
}

fn query_version(handle: HANDLE) -> Result<VirtualDriverVersion> {
    let mut output = [0u8; 20];
    ioctl(handle, IOCTL_GET_VERSION, None, Some(&mut output))?;
    Ok(VirtualDriverVersion {
        abi_version: u16::from_le_bytes(output[0..2].try_into().unwrap()),
        frame_header_size: u16::from_le_bytes(output[2..4].try_into().unwrap()),
        max_ports: u32::from_le_bytes(output[4..8].try_into().unwrap()),
        max_frame_payload: u32::from_le_bytes(output[8..12].try_into().unwrap()),
        outbound_slot_count: u32::from_le_bytes(output[12..16].try_into().unwrap()),
        port_rx_capacity: u32::from_le_bytes(output[16..20].try_into().unwrap()),
    })
}

fn parse_frames(input: &[u8], version: VirtualDriverVersion) -> Result<VecDeque<VirtualFrame>> {
    let mut frames = VecDeque::new();
    let mut offset = 0usize;
    while offset < input.len() {
        let remaining = &input[offset..];
        if remaining.len() < FRAME_HEADER_SIZE {
            return Err(protocol("short virtual frame header"));
        }
        let magic = u32::from_le_bytes(remaining[0..4].try_into().unwrap());
        let abi = u16::from_le_bytes(remaining[4..6].try_into().unwrap());
        let header_size = u16::from_le_bytes(remaining[6..8].try_into().unwrap()) as usize;
        let record_size = u32::from_le_bytes(remaining[8..12].try_into().unwrap()) as usize;
        let flags = VirtualFrameFlags(u32::from_le_bytes(remaining[12..16].try_into().unwrap()));
        let payload_size = u32::from_le_bytes(remaining[36..40].try_into().unwrap()) as usize;
        if magic != FRAME_MAGIC
            || abi != ABI_VERSION
            || header_size != FRAME_HEADER_SIZE
            || record_size != align8(header_size + payload_size)
            || record_size > remaining.len()
            || payload_size > version.max_frame_payload as usize
            || remaining[34] != 1
            || flags.bits() & !0x7 != 0
        {
            return Err(protocol(format!(
                "invalid virtual frame at offset {offset}"
            )));
        }
        let port = u16::from_le_bytes(remaining[32..34].try_into().unwrap());
        validate_port(port)?;
        frames.push_back(VirtualFrame {
            sequence: u64::from_le_bytes(remaining[16..24].try_into().unwrap()),
            write_id: u64::from_le_bytes(remaining[24..32].try_into().unwrap()),
            port,
            flags,
            payload: remaining[header_size..header_size + payload_size].to_vec(),
        });
        offset += record_size;
    }
    Ok(frames)
}

fn reassemble(frames: &[VirtualFrame], version: VirtualDriverVersion) -> Result<VirtualMessage> {
    let first = frames
        .first()
        .ok_or_else(|| protocol("empty virtual message"))?;
    if !first.flags.contains(VirtualFrameFlags::BEGIN)
        || first.flags.contains(VirtualFrameFlags::CONTINUE)
    {
        return Err(protocol("virtual message does not start with BEGIN"));
    }
    let maximum = version.max_frame_payload as usize * version.outbound_slot_count as usize;
    let mut payload = Vec::new();
    let mut previous = first;
    payload.extend_from_slice(&first.payload);
    for frame in &frames[1..] {
        if frame.port != first.port
            || frame.write_id != first.write_id
            || frame.sequence != previous.sequence + 1
            || frame.flags.contains(VirtualFrameFlags::BEGIN)
            || !frame.flags.contains(VirtualFrameFlags::CONTINUE)
        {
            return Err(protocol("inconsistent virtual message frame sequence"));
        }
        if payload.len() + frame.payload.len() > maximum {
            return Err(protocol("virtual message exceeds driver capacity"));
        }
        payload.extend_from_slice(&frame.payload);
        previous = frame;
    }
    if !previous.flags.contains(VirtualFrameFlags::END) {
        return Err(protocol("virtual message does not end with END"));
    }
    Ok(VirtualMessage {
        write_id: first.write_id,
        port: first.port,
        first_sequence: first.sequence,
        last_sequence: previous.sequence,
        payload,
    })
}

fn build_records(port: u16, write_id: u64, payload: &[u8], maximum: usize) -> Vec<Vec<u8>> {
    let count = if payload.is_empty() {
        1
    } else {
        payload.len().div_ceil(maximum)
    };
    let mut records = Vec::with_capacity(count);
    let mut offset = 0usize;
    for index in 0..count {
        let size = (payload.len() - offset).min(maximum);
        let mut flags = if index == 0 { 1 } else { 2 };
        if index + 1 == count {
            flags |= 4;
        }
        let record_size = align8(FRAME_HEADER_SIZE + size);
        let mut record = vec![0u8; record_size];
        record[0..4].copy_from_slice(&FRAME_MAGIC.to_le_bytes());
        record[4..6].copy_from_slice(&ABI_VERSION.to_le_bytes());
        record[6..8].copy_from_slice(&(FRAME_HEADER_SIZE as u16).to_le_bytes());
        record[8..12].copy_from_slice(&(record_size as u32).to_le_bytes());
        record[12..16].copy_from_slice(&(flags as u32).to_le_bytes());
        record[24..32].copy_from_slice(&write_id.to_le_bytes());
        record[32..34].copy_from_slice(&port.to_le_bytes());
        record[34] = 2;
        record[36..40].copy_from_slice(&(size as u32).to_le_bytes());
        record[FRAME_HEADER_SIZE..FRAME_HEADER_SIZE + size]
            .copy_from_slice(&payload[offset..offset + size]);
        records.push(record);
        offset += size;
    }
    records
}

fn write_overlapped(
    handle: HANDLE,
    input: &[u8],
    timeout: Option<Duration>,
    cancelled: Option<&AtomicBool>,
) -> Result<()> {
    let event = unsafe { CreateEventW(null(), TRUE, FALSE, null()) };
    if event.is_null() {
        return Err(Error::last(ErrorKind::Native, "CreateEventW"));
    }
    let mut overlapped: OVERLAPPED = unsafe { zeroed() };
    overlapped.hEvent = event;
    let mut transferred = 0u32;
    let success = unsafe {
        WriteFile(
            handle,
            input.as_ptr(),
            input.len() as u32,
            &mut transferred,
            &mut overlapped,
        )
    };
    if success != 0 {
        unsafe { CloseHandle(event) };
        return Ok(());
    }
    let error = unsafe { GetLastError() };
    if error != ERROR_IO_PENDING {
        unsafe { CloseHandle(event) };
        return Err(Error::win32(ErrorKind::Native, "WriteFile", error));
    }

    let started = Instant::now();
    loop {
        let wait = unsafe { WaitForSingleObject(event, 50) };
        if wait == WAIT_OBJECT_0 {
            break;
        }
        let is_cancelled = cancelled
            .map(|flag| flag.load(Ordering::Relaxed))
            .unwrap_or(false);
        let is_timeout = timeout
            .map(|value| started.elapsed() >= value)
            .unwrap_or(false);
        if is_cancelled || is_timeout {
            unsafe {
                CancelIoEx(handle, &overlapped);
                GetOverlappedResult(handle, &mut overlapped, &mut transferred, TRUE);
                CloseHandle(event);
            }
            return Err(Error::new(
                if is_cancelled {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Timeout
                },
                if is_cancelled {
                    "virtual write cancelled"
                } else {
                    "virtual write timed out"
                },
            ));
        }
    }
    let completed =
        unsafe { GetOverlappedResult(handle, &mut overlapped, &mut transferred, FALSE) };
    unsafe { CloseHandle(event) };
    if completed == 0 {
        Err(Error::last(ErrorKind::Native, "GetOverlappedResult"))
    } else if transferred as usize != input.len() {
        Err(protocol("com-virtual accepted a partial frame write"))
    } else {
        Ok(())
    }
}

fn validate_port(port: u16) -> Result<u16> {
    if (1..=256).contains(&port) {
        Ok(port)
    } else {
        Err(Error::new(
            ErrorKind::InvalidPort,
            "port number must be 1 through 256",
        ))
    }
}

fn parse_state(value: u8) -> Result<VirtualPortState> {
    match value {
        0 => Ok(VirtualPortState::Empty),
        1 => Ok(VirtualPortState::Creating),
        2 => Ok(VirtualPortState::Ready),
        3 => Ok(VirtualPortState::Removing),
        _ => Err(protocol(format!("invalid virtual port state {value}"))),
    }
}

const fn align8(value: usize) -> usize {
    (value + 7) & !7
}

fn protocol(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Protocol, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version() -> VirtualDriverVersion {
        VirtualDriverVersion {
            abi_version: 1,
            frame_header_size: 40,
            max_ports: 256,
            max_frame_payload: 4096,
            outbound_slot_count: 1024,
            port_rx_capacity: 65536,
        }
    }

    #[test]
    fn builds_empty_and_fragmented_injection_records() {
        let empty = build_records(3, 1, &[], 4096);
        assert_eq!(empty.len(), 1);
        assert_eq!(u32::from_le_bytes(empty[0][12..16].try_into().unwrap()), 5);
        let payload = vec![7u8; 9000];
        let records = build_records(4, 2, &payload, 4096);
        assert_eq!(records.len(), 3);
        assert_eq!(records[0][34], 2);
        assert_eq!(
            u32::from_le_bytes(records[1][12..16].try_into().unwrap()),
            2
        );
        assert_eq!(
            u32::from_le_bytes(records[2][12..16].try_into().unwrap()),
            6
        );
    }

    #[test]
    fn parses_aligned_multiple_frames() {
        let mut first = build_records(3, 8, b"abc", 4096).remove(0);
        first[34] = 1;
        first[16..24].copy_from_slice(&10u64.to_le_bytes());
        let mut second = build_records(4, 9, b"d", 4096).remove(0);
        second[34] = 1;
        second[16..24].copy_from_slice(&11u64.to_le_bytes());
        first.extend(second);
        let frames = parse_frames(&first, version()).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].payload, b"abc");
    }

    #[test]
    fn reassembles_and_rejects_invalid_sequences() {
        let frames = vec![
            VirtualFrame {
                sequence: 5,
                write_id: 2,
                port: 7,
                flags: VirtualFrameFlags::BEGIN,
                payload: vec![1],
            },
            VirtualFrame {
                sequence: 6,
                write_id: 2,
                port: 7,
                flags: VirtualFrameFlags(
                    VirtualFrameFlags::CONTINUE.bits() | VirtualFrameFlags::END.bits(),
                ),
                payload: vec![2],
            },
        ];
        assert_eq!(reassemble(&frames, version()).unwrap().payload, [1, 2]);
        let mut invalid = frames;
        invalid[1].sequence = 9;
        assert!(reassemble(&invalid, version()).is_err());
    }
}
