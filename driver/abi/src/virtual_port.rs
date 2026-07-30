//! 模块职责：定义虚拟串口总线、数据帧和内部设备通知所使用的 ABI。

use crate::{FILE_ANY_ACCESS, FILE_READ_DATA, FILE_WRITE_DATA, PortNumber, align8, ctl_code};

/// 虚拟串口数据帧的固定魔数。
// 常量或全局状态 FRAME_MAGIC：保存当前处理步骤所需的中间值。
pub const FRAME_MAGIC: u32 = u32::from_le_bytes(*b"CVRT");
/// 系统支持的最大虚拟串口数量。
// 常量或全局状态 MAX_PORTS：保存当前处理步骤所需的中间值。
pub const MAX_PORTS: usize = 256;
/// 单个数据帧允许携带的最大 payload。
// 常量或全局状态 MAX_FRAME_PAYLOAD：保存当前处理的二进制数据或缓冲区。
pub const MAX_FRAME_PAYLOAD: usize = 4096;
/// 控制器方向全局发送环的槽位数量。
// 常量或全局状态 OUTBOUND_SLOT_COUNT：保存长度、数量或容量限制。
pub const OUTBOUND_SLOT_COUNT: usize = 1024;
/// 每个虚拟串口接收环的字节容量。
// 常量或全局状态 PORT_RX_CAPACITY：保存长度、数量或容量限制。
pub const PORT_RX_CAPACITY: usize = 64 * 1024;
/// UTF-16 COM 端口名称缓冲区容量。
// 常量或全局状态 PORT_NAME_CHARS：保存当前处理步骤所需的中间值。
pub const PORT_NAME_CHARS: usize = 16;

/// 虚拟串口控制设备的私有设备类型。
// 常量或全局状态 FILE_DEVICE_COM_VIRTUAL：保存当前处理步骤所需的中间值。
pub const FILE_DEVICE_COM_VIRTUAL: u32 = 0x8338;
/// 声明当前句柄为唯一的数据通道。
// 常量或全局状态 IOCTL_CLAIM_DATA_CHANNEL：保存当前处理步骤所需的中间值。
pub const IOCTL_CLAIM_DATA_CHANNEL: u32 = ctl_code(
    FILE_DEVICE_COM_VIRTUAL,
    0x800,
    FILE_READ_DATA | FILE_WRITE_DATA,
);
/// 创建一个虚拟串口。
// 常量或全局状态 IOCTL_ADD_PORT：保存当前对象的编号、位置或唯一标识。
pub const IOCTL_ADD_PORT: u32 = ctl_code(FILE_DEVICE_COM_VIRTUAL, 0x801, FILE_WRITE_DATA);
/// 删除一个虚拟串口。
// 常量或全局状态 IOCTL_REMOVE_PORT：保存当前对象的编号、位置或唯一标识。
pub const IOCTL_REMOVE_PORT: u32 = ctl_code(FILE_DEVICE_COM_VIRTUAL, 0x802, FILE_WRITE_DATA);
/// 查询全部虚拟串口状态。
// 常量或全局状态 IOCTL_QUERY_PORTS：保存当前处理步骤所需的中间值。
pub const IOCTL_QUERY_PORTS: u32 = ctl_code(FILE_DEVICE_COM_VIRTUAL, 0x803, FILE_READ_DATA);

/// 功能驱动通知总线端口已经就绪。
// 常量或全局状态 IOCTL_INTERNAL_PORT_READY：记录对应条件或生命周期状态。
pub const IOCTL_INTERNAL_PORT_READY: u32 =
    ctl_code(FILE_DEVICE_COM_VIRTUAL, 0x900, FILE_ANY_ACCESS);
/// 功能驱动通知总线端口已被打开。
// 常量或全局状态 IOCTL_INTERNAL_PORT_OPEN：记录对应条件或生命周期状态。
pub const IOCTL_INTERNAL_PORT_OPEN: u32 = ctl_code(FILE_DEVICE_COM_VIRTUAL, 0x901, FILE_ANY_ACCESS);
/// 功能驱动通知总线端口已被关闭。
// 常量或全局状态 IOCTL_INTERNAL_PORT_CLOSE：保存当前处理步骤所需的中间值。
pub const IOCTL_INTERNAL_PORT_CLOSE: u32 =
    ctl_code(FILE_DEVICE_COM_VIRTUAL, 0x902, FILE_ANY_ACCESS);

/// 当前帧是一条串口写入的第一帧。
// 常量或全局状态 FRAME_FLAG_BEGIN：保存当前处理步骤所需的中间值。
pub const FRAME_FLAG_BEGIN: u32 = 0x0000_0001;
/// 当前帧延续前一帧的数据。
// 常量或全局状态 FRAME_FLAG_CONTINUE：保存当前处理步骤所需的中间值。
pub const FRAME_FLAG_CONTINUE: u32 = 0x0000_0002;
/// 当前帧是一条串口写入的最后一帧。
// 常量或全局状态 FRAME_FLAG_END：保存当前处理步骤所需的中间值。
pub const FRAME_FLAG_END: u32 = 0x0000_0004;

/// 虚拟串口帧的数据方向。
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// 枚举 Direction：集中表达该模块中的相关数据和行为。
pub enum Direction {
    /// 普通串口程序写入 COM，控制器读取数据帧。
    ComToController = 1,
    /// 控制器写入数据帧，普通串口程序从 COM 读取数据。
    ControllerToCom = 2,
}

/// 虚拟串口从创建到删除的生命周期状态。
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// 枚举 PortState：集中表达该模块中的相关数据和行为。
pub enum PortState {
    /// 端口编号尚未占用。
    Empty = 0,
    /// PDO 已提交，正在等待功能驱动初始化。
    Creating = 1,
    /// 功能驱动初始化完成，可以收发数据。
    Ready = 2,
    /// 设备正在从 PnP 树中移除。
    Removing = 3,
}

/// ADD_PORT IOCTL 的输入。
#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 AddPortRequest：集中表达该模块中的相关数据和行为。
pub struct AddPortRequest {
    /// 为零时自动分配，否则必须位于 1 到 256。
    pub requested_port: u16,
    /// 显式清零的结构对齐字段。
    pub reserved: u16,
}

/// ADD_PORT IOCTL 的输出。
#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 AddPortResult：集中表达该模块中的相关数据和行为。
pub struct AddPortResult {
    /// 驱动最终分配的端口编号。
    pub assigned_port: u16,
    /// 返回时的 [`PortState`] 数值。
    pub state: u8,
    /// 显式清零的结构对齐字段。
    pub reserved: u8,
    /// 用于区分同一端口编号不同创建周期的实例编号。
    pub instance_id: u64,
}

/// REMOVE_PORT IOCTL 的输入。
#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 RemovePortRequest：集中表达该模块中的相关数据和行为。
pub struct RemovePortRequest {
    /// 要删除的端口编号。
    pub port: u16,
    /// 显式清零的结构对齐字段。
    pub reserved: u16,
}

/// QUERY_PORTS 返回的一条端口状态。
#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 PortStatus：集中表达该模块中的相关数据和行为。
pub struct PortStatus {
    /// COM 端口编号。
    pub port: u16,
    /// 当前 [`PortState`] 数值。
    pub state: u8,
    /// 是否存在普通串口程序打开该端口。
    pub is_open: u8,
    /// 等待普通串口程序读取的字节数。
    pub rx_queued: u32,
    /// 等待控制器读取的字节数。
    pub tx_queued: u32,
    /// 当前端口创建周期的实例编号。
    pub instance_id: u64,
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
    /// 按端口编号排列的状态记录。
    pub ports: [PortStatus; MAX_PORTS],
}

#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 FrameHeader：集中表达该模块中的相关数据和行为。
pub struct FrameHeader {
    /// 固定为 [`FRAME_MAGIC`]。
    pub magic: u32,
    /// 包含头部、payload 和对齐填充的总字节数。
    pub record_size: u32,
    /// `FRAME_FLAG_*` 位集合。
    pub flags: u32,
    /// 当前帧携带的 payload 字节数。
    pub payload_size: u32,
    /// 全局单调递增帧序号。
    pub sequence: u64,
    /// 将多帧写入关联到同一次串口写操作的编号。
    pub write_id: u64,
    /// 目标 COM 端口编号。
    pub port: u16,
    /// [`Direction`] 的数值。
    pub direction: u8,
    /// 显式清零，避免复制结构体时泄漏对齐填充。
    pub reserved: [u8; 5],
}

impl FrameHeader {
    /// 返回当前固定帧头的字节数。
    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
    pub const fn size() -> u16 {
        core::mem::size_of::<Self>() as u16
    }

    /// 校验用户态注入记录的方向、端口、长度和对齐关系。
    // 函数 validate_for_injection：检查输入或当前状态是否满足约束。
    pub fn validate_for_injection(&self, supplied_size: usize) -> bool {
        self.magic == FRAME_MAGIC
            && self.direction == Direction::ControllerToCom as u8
            && PortNumber::new(self.port).is_some()
            && self.payload_size as usize <= MAX_FRAME_PAYLOAD
            && self.record_size as usize
                == align8(Self::size() as usize + self.payload_size as usize)
            && supplied_size == self.record_size as usize
    }
}

/// 功能驱动通知总线端口就绪时使用的内部结构。
#[repr(C)]
#[derive(Clone, Copy)]
// 结构体 InternalPortReady：集中表达该模块中的相关数据和行为。
pub struct InternalPortReady {
    /// 必须与总线当前记录一致的实例编号。
    pub instance_id: u64,
    /// 功能驱动实际注册的 COM 端口编号。
    pub assigned_port: u16,
    /// 显式清零的结构对齐字段。
    pub reserved: [u16; 3],
}

/// 从 UTF-16 `COMn` 名称解析端口编号。
// 函数 parse_port_number：读取并解析输入数据，返回校验后的结果。
pub fn parse_port_number(name: &[u16]) -> Option<u16> {
    PortNumber::parse_utf16(name).map(PortNumber::get)
}

/// 将端口编号格式化为虚拟串口 ABI 所需的 UTF-16 名称。
// 函数 format_port_number：编码或写入目标数据结构。
pub fn format_port_number(port: u16) -> [u16; PORT_NAME_CHARS] {
    PortNumber::new(port)
        .expect("driver produced an invalid COM port number")
        .write_name()
}

// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<AddPortRequest>() == 4);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<AddPortResult>() == 16);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<PortStatus>() == 24);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<PortList>() == 6152);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<FrameHeader>() == 40);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<InternalPortReady>() == 16);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // 函数 parses_and_formats_ports：读取并解析输入数据，返回校验后的结果。
    fn parses_and_formats_ports() {
        assert_eq!(parse_port_number(&format_port_number(1)), Some(1));
        assert_eq!(parse_port_number(&format_port_number(256)), Some(256));
        assert_eq!(
            parse_port_number(&[b'C' as u16, b'O' as u16, b'M' as u16, b'0' as u16, 0]),
            None
        );
    }

    #[test]
    // 函数 alignment_is_stable：封装对应处理步骤，并集中管理其状态与错误边界。
    fn alignment_is_stable() {
        assert_eq!(align8(40), 40);
        assert_eq!(align8(41), 48);
    }

    /// 固定字段偏移必须与两个用户态 SDK 的解析逻辑完全一致。
    #[test]
    // 函数 frame_header_layout_is_stable：封装对应处理步骤，并集中管理其状态与错误边界。
    fn frame_header_layout_is_stable() {
        assert_eq!(core::mem::size_of::<FrameHeader>(), 40);
        assert_eq!(core::mem::offset_of!(FrameHeader, record_size), 4);
        assert_eq!(core::mem::offset_of!(FrameHeader, flags), 8);
        assert_eq!(core::mem::offset_of!(FrameHeader, payload_size), 12);
        assert_eq!(core::mem::offset_of!(FrameHeader, sequence), 16);
        assert_eq!(core::mem::offset_of!(FrameHeader, port), 32);
        assert_eq!(core::mem::offset_of!(FrameHeader, reserved), 35);
    }

    #[test]
    // 函数 rejects_invalid_port_names：封装对应处理步骤，并集中管理其状态与错误边界。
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
    // 函数 validates_injection_record_exactly：检查输入或当前状态是否满足约束。
    fn validates_injection_record_exactly() {
        // 局部变量 header：保存当前处理步骤所需的中间值。
        let header = FrameHeader {
            magic: FRAME_MAGIC,
            record_size: align8(FrameHeader::size() as usize + 3) as u32,
            flags: FRAME_FLAG_BEGIN | FRAME_FLAG_END,
            payload_size: 3,
            sequence: 0,
            write_id: 42,
            port: 7,
            direction: Direction::ControllerToCom as u8,
            reserved: [0; 5],
        };
        assert!(header.validate_for_injection(48));
        assert!(!header.validate_for_injection(43));
        // 局部变量 wrong_direction：保存当前处理步骤所需的中间值。
        let mut wrong_direction = header;
        wrong_direction.direction = Direction::ComToController as u8;
        assert!(!wrong_direction.validate_for_injection(48));
    }
}
