//! 模块职责：集中声明 Rust SDK 与监控驱动通信所需的原生常量和 IOCTL。

// 常量或全局状态 EVENT_MAGIC：保存当前处理步骤所需的中间值。
pub(crate) const EVENT_MAGIC: u32 = 0x4E4F_4D43;
// 常量或全局状态 EVENT_HEADER_SIZE：保存长度、数量或容量限制。
pub(crate) const EVENT_HEADER_SIZE: usize = 112;
// 常量或全局状态 PORT_NAME_CHARS：保存当前处理步骤所需的中间值。
pub(crate) const PORT_NAME_CHARS: usize = 32;
// 常量或全局状态 MAX_PORTS：保存当前处理步骤所需的中间值。
pub(crate) const MAX_PORTS: usize = 256;

// 常量或全局状态 DEVICE_TYPE：保存当前处理步骤所需的中间值。
const DEVICE_TYPE: u32 = 0x8337;
// 常量或全局状态 METHOD_BUFFERED：保存当前处理步骤所需的中间值。
const METHOD_BUFFERED: u32 = 0;
// 常量或全局状态 FILE_READ_DATA：保存当前处理的二进制数据或缓冲区。
const FILE_READ_DATA: u32 = 1;
// 常量或全局状态 FILE_WRITE_DATA：保存当前处理的二进制数据或缓冲区。
const FILE_WRITE_DATA: u32 = 2;

// 常量或全局状态 fn：保存当前处理步骤所需的中间值。
const fn ctl_code(function: u32, access: u32) -> u32 {
    (DEVICE_TYPE << 16) | (access << 14) | (function << 2) | METHOD_BUFFERED
}

// 常量或全局状态 IOCTL_ADD_PORT：保存当前对象的编号、位置或唯一标识。
pub(crate) const IOCTL_ADD_PORT: u32 = ctl_code(0x800, FILE_WRITE_DATA);
// 常量或全局状态 IOCTL_REMOVE_PORT：保存当前对象的编号、位置或唯一标识。
pub(crate) const IOCTL_REMOVE_PORT: u32 = ctl_code(0x801, FILE_WRITE_DATA);
// 常量或全局状态 IOCTL_QUERY_PORTS：保存当前处理步骤所需的中间值。
pub(crate) const IOCTL_QUERY_PORTS: u32 = ctl_code(0x802, FILE_READ_DATA);
