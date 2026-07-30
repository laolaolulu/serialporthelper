//! 模块职责：定义串口监控驱动的事件、端口状态及控制请求 ABI。

use crate::{FILE_READ_DATA, FILE_WRITE_DATA, PortNumber, ctl_code};

/// 监控事件记录的固定魔数。
// 常量或全局状态 EVENT_MAGIC：保存当前处理步骤所需的中间值。
pub const EVENT_MAGIC: u32 = u32::from_le_bytes(*b"CMON");
/// 单条事件最多保留的串口数据字节数。
// 常量或全局状态 MAX_PAYLOAD：保存当前处理的二进制数据或缓冲区。
pub const MAX_PAYLOAD: usize = 4096;
/// 事件和端口状态中的 UTF-16 名称容量。
// 常量或全局状态 PORT_NAME_CHARS：保存当前处理步骤所需的中间值。
pub const PORT_NAME_CHARS: usize = 32;
/// 驱动能够同时监控的最大端口数。
// 常量或全局状态 MAX_MONITORED_PORTS：保存当前处理步骤所需的中间值。
pub const MAX_MONITORED_PORTS: usize = 256;

/// 串口监控控制设备的私有设备类型。
// 常量或全局状态 FILE_DEVICE_COM_MONITOR：保存当前处理步骤所需的中间值。
const FILE_DEVICE_COM_MONITOR: u32 = 0x8337;
/// 将端口加入监控集合。
// 常量或全局状态 IOCTL_ADD_PORT：保存当前对象的编号、位置或唯一标识。
pub const IOCTL_ADD_PORT: u32 = ctl_code(FILE_DEVICE_COM_MONITOR, 0x800, FILE_WRITE_DATA);
/// 将端口移出监控集合。
// 常量或全局状态 IOCTL_REMOVE_PORT：保存当前对象的编号、位置或唯一标识。
pub const IOCTL_REMOVE_PORT: u32 = ctl_code(FILE_DEVICE_COM_MONITOR, 0x801, FILE_WRITE_DATA);
/// 查询当前监控端口集合。
// 常量或全局状态 IOCTL_QUERY_PORTS：保存当前处理步骤所需的中间值。
pub const IOCTL_QUERY_PORTS: u32 = ctl_code(FILE_DEVICE_COM_MONITOR, 0x802, FILE_READ_DATA);

/// 被监控串口请求的数据方向。
#[repr(u8)]
#[derive(Clone, Copy)]
// 枚举 Direction：集中表达该模块中的相关数据和行为。
pub enum Direction {
    /// 用户态程序向串口发送数据。
    Tx = 1,
    /// 用户态程序从串口接收数据。
    Rx = 2,
}

/// payload 因超过上限而被截断。
// 常量或全局状态 EVENT_FLAG_TRUNCATED：保存当前处理步骤所需的中间值。
pub const EVENT_FLAG_TRUNCATED: u32 = 0x0000_0001;
/// 当前读取者落后于环形缓冲区并丢失了事件。
// 常量或全局状态 EVENT_FLAG_READER_OVERFLOW：保存当前处理步骤所需的中间值。
pub const EVENT_FLAG_READER_OVERFLOW: u32 = 0x0000_0002;

/// 一条可变长度监控事件的固定头部。
#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 EventHeader：集中表达该模块中的相关数据和行为。
pub struct EventHeader {
    /// 固定为 [`EVENT_MAGIC`]。
    pub magic: u32,
    /// 包含头部、payload 和对齐填充的总字节数。
    pub record_size: u32,
    /// `EVENT_FLAG_*` 位集合。
    pub flags: u32,
    /// 发起串口请求的进程编号。
    pub process_id: u32,
    /// 全局单调递增事件序号。
    pub sequence: u64,
    /// 由性能计数器提供的事件时间戳。
    pub timestamp_qpc: i64,
    /// 原始串口请求完成状态。
    pub status: i32,
    /// 当前记录实际携带的 payload 长度。
    pub payload_size: u32,
    /// 截断前的原始数据长度。
    pub original_size: u32,
    /// [`Direction`] 的数值。
    pub direction: u8,
    /// 保证后续 UTF-16 名称自然对齐并始终清零。
    pub reserved0: [u8; 3],
    /// 以零结尾的 UTF-16 COM 端口名称。
    pub port_name: [u16; PORT_NAME_CHARS],
}

impl EventHeader {
    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
    pub const fn size() -> u16 {
        core::mem::size_of::<Self>() as u16
    }
}

/// ADD/REMOVE IOCTL 使用的固定输入结构。
#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 PortName：集中表达该模块中的相关数据和行为。
pub struct PortName {
    /// 以零结尾的 UTF-16 COM 端口名称。
    pub name: [u16; PORT_NAME_CHARS],
}

/// QUERY_PORTS 返回的一条端口状态。
#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 PortStatus：集中表达该模块中的相关数据和行为。
pub struct PortStatus {
    /// 以零结尾的 UTF-16 COM 端口名称。
    pub name: [u16; PORT_NAME_CHARS],
    /// 当前系统是否存在该端口设备。
    pub present: u8,
    /// 当前是否启用监控。
    pub monitoring: u8,
    /// 显式清零的结构对齐字段。
    pub reserved: u16,
}

/// QUERY_PORTS 返回的固定容量端口列表。
#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 PortList：集中表达该模块中的相关数据和行为。
pub struct PortList {
    /// `ports` 中有效记录的数量。
    pub count: u32,
    /// 显式清零的结构对齐字段。
    pub reserved: u32,
    /// 按端口号排列的有效状态记录。
    pub ports: [PortStatus; MAX_MONITORED_PORTS],
}

/// 校验并解析 UTF-16 `COM1` 到 `COM256`。
// 函数 parse_port_index：读取并解析输入数据，返回校验后的结果。
pub fn parse_port_index(name: &[u16]) -> Option<u16> {
    PortNumber::parse_utf16(name).map(PortNumber::get)
}

/// 将端口编号格式化为监控 ABI 所需的 UTF-16 名称。
// 函数 format_port_name：编码或写入目标数据结构。
pub fn format_port_name(index: u16) -> [u16; PORT_NAME_CHARS] {
    PortNumber::new(index)
        .expect("driver produced an invalid COM port number")
        .write_name()
}

// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<EventHeader>() == 112);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<PortName>() == 64);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<PortStatus>() == 68);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<PortList>() == 17_416);

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    /// 固定字段偏移必须与两个用户态 SDK 的解析逻辑完全一致。
    #[test]
    // 函数 event_header_layout_is_stable：封装对应处理步骤，并集中管理其状态与错误边界。
    fn event_header_layout_is_stable() {
        assert_eq!(size_of::<EventHeader>(), 112);
        assert_eq!(offset_of!(EventHeader, record_size), 4);
        assert_eq!(offset_of!(EventHeader, flags), 8);
        assert_eq!(offset_of!(EventHeader, process_id), 12);
        assert_eq!(offset_of!(EventHeader, sequence), 16);
        assert_eq!(offset_of!(EventHeader, status), 32);
        assert_eq!(offset_of!(EventHeader, payload_size), 36);
        assert_eq!(offset_of!(EventHeader, direction), 44);
        assert_eq!(offset_of!(EventHeader, port_name), 48);
    }
}
