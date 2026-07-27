pub(crate) const ABI_VERSION: u16 = 1;
pub(crate) const EVENT_MAGIC: u32 = 0x4E4F_4D43;
pub(crate) const EVENT_HEADER_SIZE: usize = 120;
pub(crate) const PORT_NAME_CHARS: usize = 32;
pub(crate) const MAX_PORTS: usize = 256;

const DEVICE_TYPE: u32 = 0x8337;
const METHOD_BUFFERED: u32 = 0;
const FILE_READ_DATA: u32 = 1;
const FILE_WRITE_DATA: u32 = 2;

const fn ctl_code(function: u32, access: u32) -> u32 {
    (DEVICE_TYPE << 16) | (access << 14) | (function << 2) | METHOD_BUFFERED
}

pub(crate) const IOCTL_GET_VERSION: u32 = ctl_code(0x800, FILE_READ_DATA);
pub(crate) const IOCTL_ADD_PORT: u32 = ctl_code(0x801, FILE_WRITE_DATA);
pub(crate) const IOCTL_REMOVE_PORT: u32 = ctl_code(0x802, FILE_WRITE_DATA);
pub(crate) const IOCTL_QUERY_PORTS: u32 = ctl_code(0x803, FILE_READ_DATA);
