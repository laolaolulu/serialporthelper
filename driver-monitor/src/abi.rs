//! Stable binary interface shared with Win32 clients.

pub const ABI_VERSION: u16 = 1;
pub const EVENT_MAGIC: u32 = u32::from_le_bytes(*b"CMON");
pub const MAX_PAYLOAD: usize = 4096;
pub const PORT_NAME_CHARS: usize = 32;
pub const MAX_MONITORED_PORTS: usize = 256;

const FILE_DEVICE_COM_MONITOR: u32 = 0x8337;
const METHOD_BUFFERED: u32 = 0;
const FILE_READ_DATA: u32 = 0x0001;
const FILE_WRITE_DATA: u32 = 0x0002;

const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

pub const IOCTL_GET_VERSION: u32 = ctl_code(
    FILE_DEVICE_COM_MONITOR,
    0x800,
    METHOD_BUFFERED,
    FILE_READ_DATA,
);
pub const IOCTL_ADD_PORT: u32 = ctl_code(
    FILE_DEVICE_COM_MONITOR,
    0x801,
    METHOD_BUFFERED,
    FILE_WRITE_DATA,
);
pub const IOCTL_REMOVE_PORT: u32 = ctl_code(
    FILE_DEVICE_COM_MONITOR,
    0x802,
    METHOD_BUFFERED,
    FILE_WRITE_DATA,
);
pub const IOCTL_QUERY_PORTS: u32 = ctl_code(
    FILE_DEVICE_COM_MONITOR,
    0x803,
    METHOD_BUFFERED,
    FILE_READ_DATA,
);

#[repr(u8)]
#[derive(Clone, Copy)]
pub enum Direction {
    Tx = 1,
    Rx = 2,
}

pub const EVENT_FLAG_TRUNCATED: u32 = 0x0000_0001;
pub const EVENT_FLAG_READER_OVERFLOW: u32 = 0x0000_0002;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct EventHeader {
    pub magic: u32,
    pub abi_version: u16,
    pub header_size: u16,
    pub record_size: u32,
    pub flags: u32,
    pub sequence: u64,
    pub timestamp_qpc: i64,
    pub process_id: u32,
    pub direction: u8,
    pub reserved0: [u8; 3],
    pub status: i32,
    pub payload_size: u32,
    pub original_size: u32,
    pub port_name: [u16; PORT_NAME_CHARS],
    pub reserved1: u32,
}

impl EventHeader {
    pub const fn size() -> u16 {
        core::mem::size_of::<Self>() as u16
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Version {
    pub abi_version: u16,
    pub event_header_size: u16,
    pub max_payload: u32,
    pub max_monitored_ports: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PortName {
    pub name: [u16; PORT_NAME_CHARS],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PortStatus {
    pub name: [u16; PORT_NAME_CHARS],
    pub present: u8,
    pub monitoring: u8,
    pub reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PortList {
    pub count: u32,
    pub reserved: u32,
    pub ports: [PortStatus; MAX_MONITORED_PORTS],
}

impl PortList {
    pub const fn empty() -> Self {
        Self {
            count: 0,
            reserved: 0,
            ports: [PortStatus {
                name: [0; PORT_NAME_CHARS],
                present: 0,
                monitoring: 0,
                reserved: 0,
            }; MAX_MONITORED_PORTS],
        }
    }
}

/// Validates and normalizes `COM1` through `COM256`.
pub fn parse_port_index(name: &[u16]) -> Option<u16> {
    let len = name.iter().position(|ch| *ch == 0).unwrap_or(name.len());
    if !(4..PORT_NAME_CHARS).contains(&len) {
        return None;
    }
    if upper(name[0]) != b'C' as u16
        || upper(name[1]) != b'O' as u16
        || upper(name[2]) != b'M' as u16
    {
        return None;
    }

    let mut value = 0u16;
    for &ch in &name[3..len] {
        if !(b'0' as u16..=b'9' as u16).contains(&ch) {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(ch - b'0' as u16)?;
    }
    (1..=256).contains(&value).then_some(value)
}

pub fn format_port_name(index: u16) -> [u16; PORT_NAME_CHARS] {
    let mut output = [0u16; PORT_NAME_CHARS];
    output[0] = b'C' as u16;
    output[1] = b'O' as u16;
    output[2] = b'M' as u16;

    let hundreds = index / 100;
    let tens = (index / 10) % 10;
    let ones = index % 10;
    let mut cursor = 3;
    if hundreds != 0 {
        output[cursor] = b'0' as u16 + hundreds;
        cursor += 1;
    }
    if hundreds != 0 || tens != 0 {
        output[cursor] = b'0' as u16 + tens;
        cursor += 1;
    }
    output[cursor] = b'0' as u16 + ones;
    output
}

const fn upper(ch: u16) -> u16 {
    if ch >= b'a' as u16 && ch <= b'z' as u16 {
        ch - 32
    } else {
        ch
    }
}

const _: () = assert!(core::mem::size_of::<EventHeader>() == 120);
const _: () = assert!(core::mem::size_of::<Version>() == 12);
const _: () = assert!(core::mem::size_of::<PortName>() == 64);
const _: () = assert!(core::mem::size_of::<PortStatus>() == 68);
const _: () = assert!(core::mem::size_of::<PortList>() == 17_416);
