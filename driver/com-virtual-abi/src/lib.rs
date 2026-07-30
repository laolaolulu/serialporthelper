#![no_std]

//! Stable ABI shared by the two drivers and Win32 control clients.

pub const ABI_VERSION: u16 = 1;
pub const FRAME_MAGIC: u32 = u32::from_le_bytes(*b"CVRT");
pub const MAX_PORTS: usize = 256;
pub const MAX_FRAME_PAYLOAD: usize = 4096;
pub const OUTBOUND_SLOT_COUNT: usize = 1024;
pub const PORT_RX_CAPACITY: usize = 64 * 1024;
pub const PORT_NAME_CHARS: usize = 16;

pub const FILE_DEVICE_COM_VIRTUAL: u32 = 0x8338;
pub const METHOD_BUFFERED: u32 = 0;
pub const FILE_ANY_ACCESS: u32 = 0;
pub const FILE_READ_DATA: u32 = 0x0001;
pub const FILE_WRITE_DATA: u32 = 0x0002;

pub const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

pub const IOCTL_GET_VERSION: u32 = ctl_code(
    FILE_DEVICE_COM_VIRTUAL,
    0x800,
    METHOD_BUFFERED,
    FILE_READ_DATA,
);
pub const IOCTL_CLAIM_DATA_CHANNEL: u32 = ctl_code(
    FILE_DEVICE_COM_VIRTUAL,
    0x801,
    METHOD_BUFFERED,
    FILE_READ_DATA | FILE_WRITE_DATA,
);
pub const IOCTL_ADD_PORT: u32 = ctl_code(
    FILE_DEVICE_COM_VIRTUAL,
    0x802,
    METHOD_BUFFERED,
    FILE_WRITE_DATA,
);
pub const IOCTL_REMOVE_PORT: u32 = ctl_code(
    FILE_DEVICE_COM_VIRTUAL,
    0x803,
    METHOD_BUFFERED,
    FILE_WRITE_DATA,
);
pub const IOCTL_QUERY_PORTS: u32 = ctl_code(
    FILE_DEVICE_COM_VIRTUAL,
    0x804,
    METHOD_BUFFERED,
    FILE_READ_DATA,
);

pub const IOCTL_INTERNAL_PORT_READY: u32 = ctl_code(
    FILE_DEVICE_COM_VIRTUAL,
    0x900,
    METHOD_BUFFERED,
    FILE_ANY_ACCESS,
);
pub const IOCTL_INTERNAL_PORT_OPEN: u32 = ctl_code(
    FILE_DEVICE_COM_VIRTUAL,
    0x901,
    METHOD_BUFFERED,
    FILE_ANY_ACCESS,
);
pub const IOCTL_INTERNAL_PORT_CLOSE: u32 = ctl_code(
    FILE_DEVICE_COM_VIRTUAL,
    0x902,
    METHOD_BUFFERED,
    FILE_ANY_ACCESS,
);

pub const FRAME_FLAG_BEGIN: u32 = 0x0000_0001;
pub const FRAME_FLAG_CONTINUE: u32 = 0x0000_0002;
pub const FRAME_FLAG_END: u32 = 0x0000_0004;

#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    ComToController = 1,
    ControllerToCom = 2,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortState {
    Empty = 0,
    Creating = 1,
    Ready = 2,
    Removing = 3,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Version {
    pub abi_version: u16,
    pub frame_header_size: u16,
    pub max_ports: u32,
    pub max_frame_payload: u32,
    pub outbound_slot_count: u32,
    pub port_rx_capacity: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AddPortRequest {
    /// 0 requests automatic assignment; otherwise 1 through 256.
    pub requested_port: u16,
    pub reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AddPortResult {
    pub assigned_port: u16,
    pub state: u8,
    pub reserved: u8,
    pub instance_id: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RemovePortRequest {
    pub port: u16,
    pub reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PortStatus {
    pub port: u16,
    pub state: u8,
    pub is_open: u8,
    pub rx_queued: u32,
    pub tx_queued: u32,
    pub instance_id: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PortList {
    pub count: u32,
    pub reserved: u32,
    pub ports: [PortStatus; MAX_PORTS],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FrameHeader {
    pub magic: u32,
    pub abi_version: u16,
    pub header_size: u16,
    pub record_size: u32,
    pub flags: u32,
    pub sequence: u64,
    pub write_id: u64,
    pub port: u16,
    pub direction: u8,
    pub reserved0: u8,
    pub payload_size: u32,
}

impl FrameHeader {
    pub const fn size() -> u16 {
        core::mem::size_of::<Self>() as u16
    }

    pub fn validate_for_injection(&self, supplied_size: usize) -> bool {
        self.magic == FRAME_MAGIC
            && self.abi_version == ABI_VERSION
            && self.header_size as usize == core::mem::size_of::<Self>()
            && self.direction == Direction::ControllerToCom as u8
            && (1..=MAX_PORTS as u16).contains(&self.port)
            && self.payload_size as usize <= MAX_FRAME_PAYLOAD
            && self.record_size as usize
                == align8(Self::size() as usize + self.payload_size as usize)
            && supplied_size == self.record_size as usize
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct InternalPortReady {
    pub instance_id: u64,
    pub assigned_port: u16,
    pub reserved: [u16; 3],
}

pub const fn align8(value: usize) -> usize {
    (value + 7) & !7
}

pub fn parse_port_number(name: &[u16]) -> Option<u16> {
    let len = name.iter().position(|ch| *ch == 0).unwrap_or(name.len());
    if !(4..=6).contains(&len) {
        return None;
    }
    let upper = |value: u16| {
        if (b'a' as u16..=b'z' as u16).contains(&value) {
            value - 32
        } else {
            value
        }
    };
    if upper(name[0]) != b'C' as u16
        || upper(name[1]) != b'O' as u16
        || upper(name[2]) != b'M' as u16
    {
        return None;
    }
    let mut port = 0u16;
    for &ch in &name[3..len] {
        if !(b'0' as u16..=b'9' as u16).contains(&ch) {
            return None;
        }
        port = port.checked_mul(10)?.checked_add(ch - b'0' as u16)?;
    }
    (1..=MAX_PORTS as u16).contains(&port).then_some(port)
}

pub fn format_port_number(port: u16) -> [u16; PORT_NAME_CHARS] {
    let mut output = [0u16; PORT_NAME_CHARS];
    output[0] = b'C' as u16;
    output[1] = b'O' as u16;
    output[2] = b'M' as u16;
    let hundreds = port / 100;
    let tens = (port / 10) % 10;
    let ones = port % 10;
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

const _: () = assert!(core::mem::size_of::<Version>() == 20);
const _: () = assert!(core::mem::size_of::<AddPortRequest>() == 4);
const _: () = assert!(core::mem::size_of::<AddPortResult>() == 16);
const _: () = assert!(core::mem::size_of::<PortStatus>() == 24);
const _: () = assert!(core::mem::size_of::<PortList>() == 6152);
const _: () = assert!(core::mem::size_of::<FrameHeader>() == 40);
const _: () = assert!(core::mem::size_of::<InternalPortReady>() == 16);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_ports() {
        assert_eq!(parse_port_number(&format_port_number(1)), Some(1));
        assert_eq!(parse_port_number(&format_port_number(256)), Some(256));
        assert_eq!(
            parse_port_number(&[b'C' as u16, b'O' as u16, b'M' as u16, b'0' as u16, 0]),
            None
        );
    }

    #[test]
    fn alignment_is_stable() {
        assert_eq!(align8(40), 40);
        assert_eq!(align8(41), 48);
    }

    #[test]
    fn rejects_invalid_port_names() {
        assert_eq!(
            parse_port_number(&[
                b'c' as u16,
                b'o' as u16,
                b'm' as u16,
                b'2' as u16,
                b'5' as u16,
                b'6' as u16,
                0,
            ]),
            Some(256)
        );
        assert_eq!(
            parse_port_number(&[
                b'C' as u16,
                b'O' as u16,
                b'M' as u16,
                b'2' as u16,
                b'5' as u16,
                b'7' as u16,
                0,
            ]),
            None
        );
        assert_eq!(
            parse_port_number(&[
                b'C' as u16,
                b'O' as u16,
                b'M' as u16,
                b'1' as u16,
                b'X' as u16,
                0,
            ]),
            None
        );
    }

    #[test]
    fn validates_injection_record_exactly() {
        let header = FrameHeader {
            magic: FRAME_MAGIC,
            abi_version: ABI_VERSION,
            header_size: FrameHeader::size(),
            record_size: align8(FrameHeader::size() as usize + 3) as u32,
            flags: FRAME_FLAG_BEGIN | FRAME_FLAG_END,
            sequence: 0,
            write_id: 42,
            port: 7,
            direction: Direction::ControllerToCom as u8,
            reserved0: 0,
            payload_size: 3,
        };
        assert!(header.validate_for_injection(48));
        assert!(!header.validate_for_injection(43));
        let mut wrong_direction = header;
        wrong_direction.direction = Direction::ComToController as u8;
        assert!(!wrong_direction.validate_for_injection(48));
    }
}
