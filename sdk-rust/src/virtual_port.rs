//! 模块职责：提供 Rust SDK 的虚拟端口管理、帧通道和消息分片重组能力。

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

// 常量或全局状态 DEVICE_PATH：保存名称、路径或文本配置值。
const DEVICE_PATH: &str = r"\\.\com-virtual";
// 常量或全局状态 FRAME_MAGIC：保存当前处理步骤所需的中间值。
const FRAME_MAGIC: u32 = 0x5452_5643;
// 常量或全局状态 FRAME_HEADER_SIZE：保存长度、数量或容量限制。
const FRAME_HEADER_SIZE: usize = 40;
// 常量或全局状态 MAX_PORTS：保存当前处理步骤所需的中间值。
const MAX_PORTS: usize = 256;
// 常量或全局状态 MAX_FRAME_PAYLOAD：保存当前处理的二进制数据或缓冲区。
const MAX_FRAME_PAYLOAD: usize = 4096;
// 常量或全局状态 OUTBOUND_SLOT_COUNT：保存长度、数量或容量限制。
const OUTBOUND_SLOT_COUNT: usize = 1024;
// 常量或全局状态 DEVICE_TYPE：保存当前处理步骤所需的中间值。
const DEVICE_TYPE: u32 = 0x8338;
// 常量或全局状态 FILE_READ_DATA：保存当前处理的二进制数据或缓冲区。
const FILE_READ_DATA: u32 = 1;
// 常量或全局状态 FILE_WRITE_DATA：保存当前处理的二进制数据或缓冲区。
const FILE_WRITE_DATA: u32 = 2;
// 常量或全局状态 ERROR_SHARING_VIOLATION_CODE：保存操作返回的状态码或结果。
const ERROR_SHARING_VIOLATION_CODE: u32 = 32;

// 常量或全局状态 fn：保存当前处理步骤所需的中间值。
const fn ctl_code(function: u32, access: u32) -> u32 {
    (DEVICE_TYPE << 16) | (access << 14) | (function << 2)
}

// 常量或全局状态 IOCTL_CLAIM_DATA_CHANNEL：保存当前处理步骤所需的中间值。
const IOCTL_CLAIM_DATA_CHANNEL: u32 = ctl_code(0x800, FILE_READ_DATA | FILE_WRITE_DATA);
// 常量或全局状态 IOCTL_ADD_PORT：保存当前对象的编号、位置或唯一标识。
const IOCTL_ADD_PORT: u32 = ctl_code(0x801, FILE_WRITE_DATA);
// 常量或全局状态 IOCTL_REMOVE_PORT：保存当前对象的编号、位置或唯一标识。
const IOCTL_REMOVE_PORT: u32 = ctl_code(0x802, FILE_WRITE_DATA);
// 常量或全局状态 IOCTL_QUERY_PORTS：保存当前处理步骤所需的中间值。
const IOCTL_QUERY_PORTS: u32 = ctl_code(0x803, FILE_READ_DATA);

// 常量或全局状态 NEXT_WRITE_ID：保存当前对象的编号、位置或唯一标识。
static NEXT_WRITE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// 枚举 VirtualPortState：集中表达该模块中的相关数据和行为。
pub enum VirtualPortState {
    Empty,
    Creating,
    Ready,
    Removing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
// 结构体 VirtualPortInfo：集中表达该模块中的相关数据和行为。
pub struct VirtualPortInfo {
    pub port: u16,
    pub state: VirtualPortState,
    pub is_open: bool,
    pub rx_queued: u32,
    pub tx_queued: u32,
    pub instance_id: u64,
}

impl VirtualPortInfo {
    // 函数 name：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn name(&self) -> String {
        format!("COM{}", self.port)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// 结构体 VirtualFrameFlags：集中表达该模块中的相关数据和行为。
pub struct VirtualFrameFlags(u32);

impl VirtualFrameFlags {
    // 常量或全局状态 BEGIN：保存当前处理步骤所需的中间值。
    pub const BEGIN: Self = Self(1);
    // 常量或全局状态 CONTINUE：保存当前处理步骤所需的中间值。
    pub const CONTINUE: Self = Self(2);
    // 常量或全局状态 END：保存当前处理步骤所需的中间值。
    pub const END: Self = Self(4);

    // 函数 bits：查询并返回对应状态或标识值。
    pub fn bits(self) -> u32 {
        self.0
    }

    // 函数 contains：检查输入或当前状态是否满足约束。
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
// 结构体 VirtualFrame：集中表达该模块中的相关数据和行为。
pub struct VirtualFrame {
    pub sequence: u64,
    pub write_id: u64,
    pub port: u16,
    pub flags: VirtualFrameFlags,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
// 结构体 VirtualMessage：集中表达该模块中的相关数据和行为。
pub struct VirtualMessage {
    pub write_id: u64,
    pub port: u16,
    pub first_sequence: u64,
    pub last_sequence: u64,
    pub payload: Vec<u8>,
}

// 结构体 VirtualPorts：集中表达该模块中的相关数据和行为。
pub struct VirtualPorts {
    handle: HANDLE,
    read_buffer_size: usize,
}

unsafe impl Send for VirtualPorts {}
unsafe impl Sync for VirtualPorts {}

fn matches_virtual_instance(id: &str, port: &str) -> bool {
    let id = id.to_ascii_uppercase();
    id.strip_prefix(r"COMVIRTUAL\PORT\")
        .is_some_and(|tail| !tail.contains('\\') && tail.rsplit('&').next() == Some(port))
}

fn reconcile_label(port: u16) -> std::result::Result<(), String> {
    use windows_sys::Win32::{Devices::DeviceAndDriverInstallation::*, System::Registry::*};
    let name = format!("COM{port}");
    let wait = unsafe { CMP_WaitNoPendingInstallEvents(3000) };
    if wait != WAIT_OBJECT_0 && wait != WAIT_TIMEOUT {
        return Err(format!("PnP wait {wait}"));
    }
    let ids = crate::present_device_ids("com-virtual").map_err(|e| e.to_string())?;
    for id in ids.split(|c| *c == 0).take_while(|id| !id.is_empty()) {
        let path = String::from_utf16_lossy(id);
        if !matches_virtual_instance(&path, &name) {
            continue;
        }
        let key = format!(r"SYSTEM\CurrentControlSet\Enum\{path}");
        let read = |suffix: &str, value: &str| {
            let mut text = [0u16; 128];
            let mut bytes = std::mem::size_of_val(&text) as u32;
            let rc = unsafe {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    wide(format!("{key}{suffix}")).as_ptr(),
                    wide(value).as_ptr(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    text.as_mut_ptr().cast(),
                    &mut bytes,
                )
            };
            if rc != ERROR_SUCCESS {
                return String::new();
            }
            String::from_utf16_lossy(
                &text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())],
            )
        };
        if !read(r"\Device Parameters", "PortName").eq_ignore_ascii_case(&name) {
            continue;
        }
        let label = format!("com-virtual ({name})");
        if read("", "FriendlyName") == label {
            return Ok(());
        }
        let mut node = 0;
        let rc = unsafe { CM_Locate_DevNodeW(&mut node, wide(&path).as_ptr(), 0) };
        if rc != CR_SUCCESS {
            return Err(format!("locate {rc}"));
        }
        let data = wide(&label);
        let rc = unsafe {
            CM_Set_DevNode_Registry_PropertyW(
                node,
                CM_DRP_FRIENDLYNAME,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
                0,
            )
        };
        if rc != CR_SUCCESS {
            return Err(format!("set FriendlyName CONFIGRET {rc}"));
        }
        if read("", "FriendlyName") != label {
            return Err("label verification failed".into());
        }
        return Ok(());
    }
    Err("no matching present device and PortName".into())
}

#[test]
fn label_matches_only_requested_virtual_port() {
    assert!(matches_virtual_instance(
        r"COMVIRTUAL\PORT\1&148c9851&1&COM20",
        "COM20"
    ));
    assert!(!matches_virtual_instance(
        r"COMVIRTUAL\PORT\1&148c9851&1&COM20",
        "COM2"
    ));
    assert!(!matches_virtual_instance(r"USB\PORT\1&COM20", "COM20"));
}

impl VirtualPorts {
    // 函数 open：打开对应设备或系统资源并返回受管句柄。
    pub(crate) fn open(read_buffer_size: usize) -> Result<Self> {
        // 局部变量 handle：保存对应的系统资源或同步对象句柄。
        let handle = open_handle()?;
        // 局部变量 minimum：保存长度、数量或容量限制。
        let minimum = align8(FRAME_HEADER_SIZE + MAX_FRAME_PAYLOAD);
        if read_buffer_size < minimum {
            unsafe { CloseHandle(handle) };
            return Err(Error::new(
                ErrorKind::Protocol,
                format!("virtual_read_buffer_size must be at least {minimum} bytes"),
            ));
        }
        Ok(Self {
            handle,
            read_buffer_size,
        })
    }

    // 函数 create_port：创建并配置对应对象或设备资源。
    pub fn create_port(&self, requested: Option<u16>) -> Result<VirtualPortInfo> {
        // 局部变量 port：保存当前对象的编号、位置或唯一标识。
        let port = requested.map(validate_port).transpose()?.unwrap_or(0);
        // 局部变量 input：保存当前处理的二进制数据或缓冲区。
        let mut input = [0u8; 4];
        input[..2].copy_from_slice(&port.to_le_bytes());
        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        let mut output = [0u8; 16];
        ioctl(self.handle, IOCTL_ADD_PORT, Some(&input), Some(&mut output))?;
        let assigned = u16::from_le_bytes(output[0..2].try_into().unwrap());
        // The Ports class installer can replace the label after the bus reports Ready.
        // A cosmetic update must never turn a successful create into a leaked port.
        if let Err(reason) = reconcile_label(assigned) {
            eprintln!("Use COM{assigned}: could not synchronize the device label: {reason}");
        }
        Ok(VirtualPortInfo {
            port: assigned,
            state: parse_state(output[2])?,
            is_open: false,
            rx_queued: 0,
            tx_queued: 0,
            instance_id: u64::from_le_bytes(output[8..16].try_into().unwrap()),
        })
    }

    // 函数 remove_port：移除指定对象并清理关联状态。
    pub fn remove_port(&self, port: u16) -> Result<()> {
        // 局部变量 input：保存当前处理的二进制数据或缓冲区。
        let mut input = [0u8; 4];
        input[..2].copy_from_slice(&validate_port(port)?.to_le_bytes());
        ioctl(self.handle, IOCTL_REMOVE_PORT, Some(&input), None)
    }

    // 函数 query_ports：查询并返回对应状态或标识值。
    pub fn query_ports(&self) -> Result<Vec<VirtualPortInfo>> {
        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        let mut output = vec![0u8; 8 + MAX_PORTS * 24];
        ioctl(self.handle, IOCTL_QUERY_PORTS, None, Some(&mut output))?;
        // 局部变量 count：保存长度、数量或容量限制。
        let count = u32::from_le_bytes(output[0..4].try_into().unwrap()) as usize;
        if count > MAX_PORTS {
            return Err(protocol("invalid virtual port count"));
        }
        // 局部变量 ports：保存当前处理步骤所需的中间值。
        let mut ports = Vec::with_capacity(count);
        for index in 0..count {
            // 局部变量 item：保存当前处理步骤所需的中间值。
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

    // 函数 open_frame_channel：打开对应设备或系统资源并返回受管句柄。
    pub fn open_frame_channel(&self) -> Result<FrameChannel> {
        Ok(FrameChannel {
            core: DataChannel::open(self.read_buffer_size)?,
        })
    }

    // 函数 open_message_channel：打开对应设备或系统资源并返回受管句柄。
    pub fn open_message_channel(&self) -> Result<MessageChannel> {
        Ok(MessageChannel {
            core: DataChannel::open(self.read_buffer_size)?,
        })
    }
}

impl Drop for VirtualPorts {
    // 函数 drop：释放持有的句柄、内存或同步资源。
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

// 结构体 FrameChannel：集中表达该模块中的相关数据和行为。
pub struct FrameChannel {
    core: DataChannel,
}

impl FrameChannel {
    // 函数 read_frame：读取并解析输入数据，返回校验后的结果。
    pub fn read_frame(&self) -> Result<VirtualFrame> {
        self.core.read_frame(None, None)
    }

    // 函数 read_frame_timeout：读取并解析输入数据，返回校验后的结果。
    pub fn read_frame_timeout(&self, timeout: Duration) -> Result<VirtualFrame> {
        self.core.read_frame(Some(timeout), None)
    }

    // 函数 read_frame_cancellable：读取并解析输入数据，返回校验后的结果。
    pub fn read_frame_cancellable(
        &self,
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Result<VirtualFrame> {
        self.core.read_frame(timeout, Some(cancelled))
    }

    // 函数 write：编码或写入目标数据结构。
    pub fn write(&self, port: u16, payload: &[u8]) -> Result<()> {
        self.core.write(port, payload, None, None)
    }

    // 函数 write_timeout：编码或写入目标数据结构。
    pub fn write_timeout(&self, port: u16, payload: &[u8], timeout: Duration) -> Result<()> {
        self.core.write(port, payload, Some(timeout), None)
    }

    // 函数 write_cancellable：编码或写入目标数据结构。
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

// 结构体 MessageChannel：集中表达该模块中的相关数据和行为。
pub struct MessageChannel {
    core: DataChannel,
}

impl MessageChannel {
    // 函数 read_message：读取并解析输入数据，返回校验后的结果。
    pub fn read_message(&self) -> Result<VirtualMessage> {
        self.read_message_with(None, None)
    }

    // 函数 read_message_timeout：读取并解析输入数据，返回校验后的结果。
    pub fn read_message_timeout(&self, timeout: Duration) -> Result<VirtualMessage> {
        self.read_message_with(Some(timeout), None)
    }

    // 函数 read_message_cancellable：读取并解析输入数据，返回校验后的结果。
    pub fn read_message_cancellable(
        &self,
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Result<VirtualMessage> {
        self.read_message_with(timeout, Some(cancelled))
    }

    // 函数 write：编码或写入目标数据结构。
    pub fn write(&self, port: u16, payload: &[u8]) -> Result<()> {
        self.core.write(port, payload, None, None)
    }

    // 函数 write_timeout：编码或写入目标数据结构。
    pub fn write_timeout(&self, port: u16, payload: &[u8], timeout: Duration) -> Result<()> {
        self.core.write(port, payload, Some(timeout), None)
    }

    // 函数 write_cancellable：编码或写入目标数据结构。
    pub fn write_cancellable(
        &self,
        port: u16,
        payload: &[u8],
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Result<()> {
        self.core.write(port, payload, timeout, Some(cancelled))
    }

    // 函数 read_message_with：读取并解析输入数据，返回校验后的结果。
    fn read_message_with(
        &self,
        timeout: Option<Duration>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<VirtualMessage> {
        // 局部变量 started：保存当前处理步骤所需的中间值。
        let started = Instant::now();
        // 局部变量 frames：保存当前处理步骤所需的中间值。
        let mut frames = vec![self.core.read_frame(timeout, cancelled)?];
        // 局部变量 maximum：保存长度、数量或容量限制。
        let maximum = MAX_FRAME_PAYLOAD * OUTBOUND_SLOT_COUNT;
        // 局部变量 payload_size：保存长度、数量或容量限制。
        let mut payload_size = frames[0].payload.len();
        while !frames
            .last()
            .unwrap()
            .flags
            .contains(VirtualFrameFlags::END)
        {
            if frames.len() >= OUTBOUND_SLOT_COUNT {
                return Err(protocol("virtual message exceeds driver frame capacity"));
            }
            // 局部变量 remaining：保存当前处理步骤所需的中间值。
            let remaining = timeout.map(|limit| limit.saturating_sub(started.elapsed()));
            // 局部变量 frame：保存当前处理的二进制数据或缓冲区。
            let frame = self.core.read_frame(remaining, cancelled)?;
            payload_size += frame.payload.len();
            if payload_size > maximum {
                return Err(protocol("virtual message exceeds driver byte capacity"));
            }
            frames.push(frame);
        }
        reassemble(&frames)
    }
}

// 结构体 DataChannel：集中表达该模块中的相关数据和行为。
struct DataChannel {
    handle: HANDLE,
    read_buffer_size: usize,
    pending: Mutex<VecDeque<VirtualFrame>>,
    write_lock: Mutex<()>,
}

unsafe impl Send for DataChannel {}
unsafe impl Sync for DataChannel {}

impl DataChannel {
    // 函数 open：打开对应设备或系统资源并返回受管句柄。
    fn open(read_buffer_size: usize) -> Result<Self> {
        // 局部变量 handle：保存对应的系统资源或同步对象句柄。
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
            read_buffer_size,
            pending: Mutex::new(VecDeque::new()),
            write_lock: Mutex::new(()),
        })
    }

    // 函数 read_frame：读取并解析输入数据，返回校验后的结果。
    fn read_frame(
        &self,
        timeout: Option<Duration>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<VirtualFrame> {
        if let Some(frame) = self.pending.lock().unwrap().pop_front() {
            return Ok(frame);
        }
        // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
        let mut buffer = vec![0u8; self.read_buffer_size];
        // 局部变量 read：保存当前处理步骤所需的中间值。
        let read = read_overlapped(self.handle, &mut buffer, timeout, cancelled)?;
        // 局部变量 frames：保存当前处理步骤所需的中间值。
        let mut frames = parse_frames(&buffer[..read])?;
        // 局部变量 first：保存当前处理步骤所需的中间值。
        let first = frames
            .pop_front()
            .ok_or_else(|| protocol("com-virtual returned no frame"))?;
        self.pending.lock().unwrap().append(&mut frames);
        Ok(first)
    }

    // 函数 write：编码或写入目标数据结构。
    fn write(
        &self,
        port: u16,
        payload: &[u8],
        timeout: Option<Duration>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<()> {
        // 局部变量 port：保存当前对象的编号、位置或唯一标识。
        let port = validate_port(port)?;
        // 局部变量 _guard：保存当前处理步骤所需的中间值。
        let _guard = self.write_lock.lock().unwrap();
        // 局部变量 write_id：保存当前对象的编号、位置或唯一标识。
        let write_id = NEXT_WRITE_ID.fetch_add(1, Ordering::Relaxed) + 1;
        // 局部变量 records：保存当前处理步骤所需的中间值。
        let records = build_records(port, write_id, payload, MAX_FRAME_PAYLOAD);
        // 局部变量 started：保存当前处理步骤所需的中间值。
        let started = Instant::now();
        for record in records {
            // 局部变量 remaining：保存当前处理步骤所需的中间值。
            let remaining = timeout.map(|limit| limit.saturating_sub(started.elapsed()));
            write_overlapped(self.handle, &record, remaining, cancelled)?;
        }
        Ok(())
    }
}

impl Drop for DataChannel {
    // 函数 drop：释放持有的句柄、内存或同步资源。
    fn drop(&mut self) {
        unsafe {
            CancelIoEx(self.handle, null());
            CloseHandle(self.handle);
        }
    }
}

// 函数 open_handle：打开对应设备或系统资源并返回受管句柄。
fn open_handle() -> Result<HANDLE> {
    // 局部变量 path：保存名称、路径或文本配置值。
    let path = wide(DEVICE_PATH);
    // 局部变量 handle：保存对应的系统资源或同步对象句柄。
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

// 函数 parse_frames：读取并解析输入数据，返回校验后的结果。
fn parse_frames(input: &[u8]) -> Result<VecDeque<VirtualFrame>> {
    // 局部变量 frames：保存当前处理步骤所需的中间值。
    let mut frames = VecDeque::new();
    // 局部变量 offset：保存当前对象的编号、位置或唯一标识。
    let mut offset = 0usize;
    while offset < input.len() {
        // 局部变量 remaining：保存当前处理步骤所需的中间值。
        let remaining = &input[offset..];
        if remaining.len() < FRAME_HEADER_SIZE {
            return Err(protocol("short virtual frame header"));
        }
        // 局部变量 magic：保存当前处理步骤所需的中间值。
        let magic = u32::from_le_bytes(remaining[0..4].try_into().unwrap());
        // 局部变量 record_size：保存长度、数量或容量限制。
        let record_size = u32::from_le_bytes(remaining[4..8].try_into().unwrap()) as usize;
        // 局部变量 flags：保存当前处理步骤所需的中间值。
        let flags = VirtualFrameFlags(u32::from_le_bytes(remaining[8..12].try_into().unwrap()));
        // 局部变量 payload_size：保存长度、数量或容量限制。
        let payload_size = u32::from_le_bytes(remaining[12..16].try_into().unwrap()) as usize;
        if magic != FRAME_MAGIC
            || record_size != align8(FRAME_HEADER_SIZE + payload_size)
            || record_size > remaining.len()
            || payload_size > MAX_FRAME_PAYLOAD
            || remaining[34] != 1
            || flags.bits() & !0x7 != 0
        {
            return Err(protocol(format!(
                "invalid virtual frame at offset {offset}"
            )));
        }
        // 局部变量 port：保存当前对象的编号、位置或唯一标识。
        let port = u16::from_le_bytes(remaining[32..34].try_into().unwrap());
        validate_port(port)?;
        frames.push_back(VirtualFrame {
            sequence: u64::from_le_bytes(remaining[16..24].try_into().unwrap()),
            write_id: u64::from_le_bytes(remaining[24..32].try_into().unwrap()),
            port,
            flags,
            payload: remaining[FRAME_HEADER_SIZE..FRAME_HEADER_SIZE + payload_size].to_vec(),
        });
        offset += record_size;
    }
    Ok(frames)
}

// 函数 reassemble：复制或组合数据并生成完整结果。
fn reassemble(frames: &[VirtualFrame]) -> Result<VirtualMessage> {
    // 局部变量 first：保存当前处理步骤所需的中间值。
    let first = frames
        .first()
        .ok_or_else(|| protocol("empty virtual message"))?;
    if !first.flags.contains(VirtualFrameFlags::BEGIN)
        || first.flags.contains(VirtualFrameFlags::CONTINUE)
    {
        return Err(protocol("virtual message does not start with BEGIN"));
    }
    // 局部变量 maximum：保存长度、数量或容量限制。
    let maximum = MAX_FRAME_PAYLOAD * OUTBOUND_SLOT_COUNT;
    // 局部变量 payload：保存当前处理的二进制数据或缓冲区。
    let mut payload = Vec::new();
    // 局部变量 previous：保存当前处理步骤所需的中间值。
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

// 函数 build_records：编码或写入目标数据结构。
fn build_records(port: u16, write_id: u64, payload: &[u8], maximum: usize) -> Vec<Vec<u8>> {
    // 局部变量 count：保存长度、数量或容量限制。
    let count = if payload.is_empty() {
        1
    } else {
        payload.len().div_ceil(maximum)
    };
    // 局部变量 records：保存当前处理步骤所需的中间值。
    let mut records = Vec::with_capacity(count);
    // 局部变量 offset：保存当前对象的编号、位置或唯一标识。
    let mut offset = 0usize;
    for index in 0..count {
        // 局部变量 size：保存长度、数量或容量限制。
        let size = (payload.len() - offset).min(maximum);
        // 局部变量 flags：保存当前处理步骤所需的中间值。
        let mut flags = if index == 0 { 1 } else { 2 };
        if index + 1 == count {
            flags |= 4;
        }
        // 局部变量 record_size：保存长度、数量或容量限制。
        let record_size = align8(FRAME_HEADER_SIZE + size);
        // 局部变量 record：保存当前处理的二进制数据或缓冲区。
        let mut record = vec![0u8; record_size];
        record[0..4].copy_from_slice(&FRAME_MAGIC.to_le_bytes());
        record[4..8].copy_from_slice(&(record_size as u32).to_le_bytes());
        record[8..12].copy_from_slice(&(flags as u32).to_le_bytes());
        record[12..16].copy_from_slice(&(size as u32).to_le_bytes());
        record[24..32].copy_from_slice(&write_id.to_le_bytes());
        record[32..34].copy_from_slice(&port.to_le_bytes());
        record[34] = 2;
        record[FRAME_HEADER_SIZE..FRAME_HEADER_SIZE + size]
            .copy_from_slice(&payload[offset..offset + size]);
        records.push(record);
        offset += size;
    }
    records
}

// 函数 write_overlapped：编码或写入目标数据结构。
fn write_overlapped(
    handle: HANDLE,
    input: &[u8],
    timeout: Option<Duration>,
    cancelled: Option<&AtomicBool>,
) -> Result<()> {
    // 局部变量 event：保存对应的系统资源或同步对象句柄。
    let event = unsafe { CreateEventW(null(), TRUE, FALSE, null()) };
    if event.is_null() {
        return Err(Error::last(ErrorKind::Native, "CreateEventW"));
    }
    // 局部变量 overlapped：保存当前处理步骤所需的中间值。
    let mut overlapped: OVERLAPPED = unsafe { zeroed() };
    overlapped.hEvent = event;
    // 局部变量 transferred：保存当前处理步骤所需的中间值。
    let mut transferred = 0u32;
    // 局部变量 success：保存当前处理步骤所需的中间值。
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
    // 局部变量 error：保存操作返回的状态码或结果。
    let error = unsafe { GetLastError() };
    if error != ERROR_IO_PENDING {
        unsafe { CloseHandle(event) };
        return Err(Error::win32(ErrorKind::Native, "WriteFile", error));
    }

    // 局部变量 started：保存当前处理步骤所需的中间值。
    let started = Instant::now();
    loop {
        // 局部变量 wait：保存当前处理步骤所需的中间值。
        let wait = unsafe { WaitForSingleObject(event, 50) };
        if wait == WAIT_OBJECT_0 {
            break;
        }
        // 局部变量 is_cancelled：保存当前处理步骤所需的中间值。
        let is_cancelled = cancelled
            .map(|flag| flag.load(Ordering::Relaxed))
            .unwrap_or(false);
        // 局部变量 is_timeout：保存超时或时间边界。
        let is_timeout = timeout
            .map(|value| started.elapsed() >= value)
            .unwrap_or(false);
        if is_cancelled || is_timeout {
            unsafe {
                CancelIoEx(handle, &overlapped);
                GetOverlappedResult(handle, &overlapped, &mut transferred, TRUE);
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
    // 局部变量 completed：保存当前处理步骤所需的中间值。
    let completed = unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, FALSE) };
    unsafe { CloseHandle(event) };
    if completed == 0 {
        Err(Error::last(ErrorKind::Native, "GetOverlappedResult"))
    } else if transferred as usize != input.len() {
        Err(protocol("com-virtual accepted a partial frame write"))
    } else {
        Ok(())
    }
}

// 函数 validate_port：检查输入或当前状态是否满足约束。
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

// 函数 parse_state：读取并解析输入数据，返回校验后的结果。
fn parse_state(value: u8) -> Result<VirtualPortState> {
    match value {
        0 => Ok(VirtualPortState::Empty),
        1 => Ok(VirtualPortState::Creating),
        2 => Ok(VirtualPortState::Ready),
        3 => Ok(VirtualPortState::Removing),
        _ => Err(protocol(format!("invalid virtual port state {value}"))),
    }
}

// 常量或全局状态 fn：保存当前处理步骤所需的中间值。
const fn align8(value: usize) -> usize {
    (value + 7) & !7
}

// 函数 protocol：封装对应处理步骤，并集中管理其状态与错误边界。
fn protocol(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Protocol, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // 函数 builds_empty_and_fragmented_injection_records：编码或写入目标数据结构。
    fn builds_empty_and_fragmented_injection_records() {
        // 局部变量 empty：保存当前处理步骤所需的中间值。
        let empty = build_records(3, 1, &[], 4096);
        assert_eq!(empty.len(), 1);
        assert_eq!(u32::from_le_bytes(empty[0][8..12].try_into().unwrap()), 5);
        // 局部变量 payload：保存当前处理的二进制数据或缓冲区。
        let payload = vec![7u8; 9000];
        // 局部变量 records：保存当前处理步骤所需的中间值。
        let records = build_records(4, 2, &payload, 4096);
        assert_eq!(records.len(), 3);
        assert_eq!(records[0][34], 2);
        assert_eq!(u32::from_le_bytes(records[1][8..12].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(records[2][8..12].try_into().unwrap()), 6);
    }

    #[test]
    // 函数 parses_aligned_multiple_frames：读取并解析输入数据，返回校验后的结果。
    fn parses_aligned_multiple_frames() {
        // 局部变量 first：保存当前处理步骤所需的中间值。
        let mut first = build_records(3, 8, b"abc", 4096).remove(0);
        first[34] = 1;
        first[16..24].copy_from_slice(&10u64.to_le_bytes());
        // 局部变量 second：保存当前处理步骤所需的中间值。
        let mut second = build_records(4, 9, b"d", 4096).remove(0);
        second[34] = 1;
        second[16..24].copy_from_slice(&11u64.to_le_bytes());
        first.extend(second);
        // 局部变量 frames：保存当前处理步骤所需的中间值。
        let frames = parse_frames(&first).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].payload, b"abc");
    }

    #[test]
    // 函数 reassembles_and_rejects_invalid_sequences：复制或组合数据并生成完整结果。
    fn reassembles_and_rejects_invalid_sequences() {
        // 局部变量 frames：保存当前处理步骤所需的中间值。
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
        assert_eq!(reassemble(&frames).unwrap().payload, [1, 2]);
        // 局部变量 invalid：保存当前对象的编号、位置或唯一标识。
        let mut invalid = frames;
        invalid[1].sequence = 9;
        assert!(reassemble(&invalid).is_err());
    }
}
