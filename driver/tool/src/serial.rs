//! 模块职责：声明 Windows 串口 IOCTL、数据结构和虚拟串口的默认配置。

use com_abi::ctl_code;

/// Windows 串口设备类型编号。
// 常量或全局状态 FILE_DEVICE_SERIAL_PORT：保存当前对象的编号、位置或唯一标识。
pub const FILE_DEVICE_SERIAL_PORT: u32 = 0x001b;
/// 标准串口 IOCTL 不额外限制句柄访问掩码。
// 常量或全局状态 FILE_ANY_ACCESS：保存当前处理步骤所需的中间值。
const FILE_ANY_ACCESS: u32 = 0;

/// 按 Windows CTL_CODE 规则构造一个串口 IOCTL。
// 常量或全局状态 fn：保存当前处理步骤所需的中间值。
const fn serial_ioctl(function: u32) -> u32 {
    ctl_code(FILE_DEVICE_SERIAL_PORT, function, FILE_ANY_ACCESS)
}

// 以下编号必须与 ntddser.h 保持一致，分别覆盖参数设置、状态查询和等待事件。
// 常量或全局状态 IOCTL_SERIAL_SET_BAUD_RATE：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_BAUD_RATE: u32 = serial_ioctl(1);
// 常量或全局状态 IOCTL_SERIAL_SET_QUEUE_SIZE：保存长度、数量或容量限制。
pub const IOCTL_SERIAL_SET_QUEUE_SIZE: u32 = serial_ioctl(2);
// 常量或全局状态 IOCTL_SERIAL_SET_LINE_CONTROL：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_LINE_CONTROL: u32 = serial_ioctl(3);
// 常量或全局状态 IOCTL_SERIAL_SET_BREAK_ON：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_BREAK_ON: u32 = serial_ioctl(4);
// 常量或全局状态 IOCTL_SERIAL_SET_BREAK_OFF：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_BREAK_OFF: u32 = serial_ioctl(5);
// 常量或全局状态 IOCTL_SERIAL_IMMEDIATE_CHAR：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_IMMEDIATE_CHAR: u32 = serial_ioctl(6);
// 常量或全局状态 IOCTL_SERIAL_SET_TIMEOUTS：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_TIMEOUTS: u32 = serial_ioctl(7);
// 常量或全局状态 IOCTL_SERIAL_GET_TIMEOUTS：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_GET_TIMEOUTS: u32 = serial_ioctl(8);
// 常量或全局状态 IOCTL_SERIAL_SET_DTR：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_DTR: u32 = serial_ioctl(9);
// 常量或全局状态 IOCTL_SERIAL_CLR_DTR：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_CLR_DTR: u32 = serial_ioctl(10);
// 常量或全局状态 IOCTL_SERIAL_RESET_DEVICE：保存对应的系统资源或同步对象句柄。
pub const IOCTL_SERIAL_RESET_DEVICE: u32 = serial_ioctl(11);
// 常量或全局状态 IOCTL_SERIAL_SET_RTS：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_RTS: u32 = serial_ioctl(12);
// 常量或全局状态 IOCTL_SERIAL_CLR_RTS：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_CLR_RTS: u32 = serial_ioctl(13);
// 常量或全局状态 IOCTL_SERIAL_SET_XOFF：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_XOFF: u32 = serial_ioctl(14);
// 常量或全局状态 IOCTL_SERIAL_SET_XON：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_XON: u32 = serial_ioctl(15);
// 常量或全局状态 IOCTL_SERIAL_GET_WAIT_MASK：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_GET_WAIT_MASK: u32 = serial_ioctl(16);
// 常量或全局状态 IOCTL_SERIAL_SET_WAIT_MASK：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_WAIT_MASK: u32 = serial_ioctl(17);
// 常量或全局状态 IOCTL_SERIAL_WAIT_ON_MASK：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_WAIT_ON_MASK: u32 = serial_ioctl(18);
// 常量或全局状态 IOCTL_SERIAL_PURGE：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_PURGE: u32 = serial_ioctl(19);
// 常量或全局状态 IOCTL_SERIAL_GET_BAUD_RATE：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_GET_BAUD_RATE: u32 = serial_ioctl(20);
// 常量或全局状态 IOCTL_SERIAL_GET_LINE_CONTROL：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_GET_LINE_CONTROL: u32 = serial_ioctl(21);
// 常量或全局状态 IOCTL_SERIAL_GET_CHARS：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_GET_CHARS: u32 = serial_ioctl(22);
// 常量或全局状态 IOCTL_SERIAL_SET_CHARS：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_CHARS: u32 = serial_ioctl(23);
// 常量或全局状态 IOCTL_SERIAL_GET_HANDFLOW：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_GET_HANDFLOW: u32 = serial_ioctl(24);
// 常量或全局状态 IOCTL_SERIAL_SET_HANDFLOW：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_SET_HANDFLOW: u32 = serial_ioctl(25);
// 常量或全局状态 IOCTL_SERIAL_GET_MODEMSTATUS：保存操作返回的状态码或结果。
pub const IOCTL_SERIAL_GET_MODEMSTATUS: u32 = serial_ioctl(26);
// 常量或全局状态 IOCTL_SERIAL_GET_COMMSTATUS：保存操作返回的状态码或结果。
pub const IOCTL_SERIAL_GET_COMMSTATUS: u32 = serial_ioctl(27);
// 常量或全局状态 IOCTL_SERIAL_GET_PROPERTIES：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_GET_PROPERTIES: u32 = serial_ioctl(29);
// 常量或全局状态 IOCTL_SERIAL_GET_DTRRTS：保存当前处理步骤所需的中间值。
pub const IOCTL_SERIAL_GET_DTRRTS: u32 = serial_ioctl(30);

// 清理掩码：终止或清空发送/接收方向的挂起操作。
// 常量或全局状态 SERIAL_PURGE_TXABORT：保存当前处理步骤所需的中间值。
pub const SERIAL_PURGE_TXABORT: u32 = 0x0000_0001;
// 常量或全局状态 SERIAL_PURGE_RXABORT：保存当前处理步骤所需的中间值。
pub const SERIAL_PURGE_RXABORT: u32 = 0x0000_0002;
// 常量或全局状态 SERIAL_PURGE_TXCLEAR：保存当前处理步骤所需的中间值。
pub const SERIAL_PURGE_TXCLEAR: u32 = 0x0000_0004;
// 常量或全局状态 SERIAL_PURGE_RXCLEAR：保存当前处理步骤所需的中间值。
pub const SERIAL_PURGE_RXCLEAR: u32 = 0x0000_0008;
// 等待事件、DTR/RTS 输出状态及模拟调制解调器输入状态。
// 常量或全局状态 SERIAL_EV_RXCHAR：保存当前处理步骤所需的中间值。
pub const SERIAL_EV_RXCHAR: u32 = 0x0000_0001;
// 常量或全局状态 SERIAL_EV_TXEMPTY：保存当前处理步骤所需的中间值。
pub const SERIAL_EV_TXEMPTY: u32 = 0x0000_0004;
// 常量或全局状态 SERIAL_DTR_STATE：保存当前请求、上下文或配置状态。
pub const SERIAL_DTR_STATE: u32 = 0x0000_0001;
// 常量或全局状态 SERIAL_RTS_STATE：保存当前请求、上下文或配置状态。
pub const SERIAL_RTS_STATE: u32 = 0x0000_0002;
// 常量或全局状态 SERIAL_MSR_CTS：保存当前处理步骤所需的中间值。
pub const SERIAL_MSR_CTS: u32 = 0x10;
// 常量或全局状态 SERIAL_MSR_DSR：保存当前处理步骤所需的中间值。
pub const SERIAL_MSR_DSR: u32 = 0x20;
// 常量或全局状态 SERIAL_MSR_DCD：保存当前处理步骤所需的中间值。
pub const SERIAL_MSR_DCD: u32 = 0x80;

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_BAUD_RATE：当前波特率。
// 结构体 SerialBaudRate：集中表达该模块中的相关数据和行为。
pub struct SerialBaudRate {
    /// 每秒传输的符号数；虚拟端口只保存该值，不模拟物理速率。
    pub baud_rate: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_LINE_CONTROL：数据位、校验和停止位设置。
// 结构体 SerialLineControl：集中表达该模块中的相关数据和行为。
pub struct SerialLineControl {
    /// Windows SERIAL_STOP_BITS 枚举值。
    pub stop_bits: u8,
    /// Windows SERIAL_PARITY 枚举值。
    pub parity: u8,
    /// 每个字符的数据位数。
    pub word_length: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_TIMEOUTS：读写超时计算参数。
// 结构体 SerialTimeouts：集中表达该模块中的相关数据和行为。
pub struct SerialTimeouts {
    pub read_interval_timeout: u32,
    pub read_total_timeout_multiplier: u32,
    pub read_total_timeout_constant: u32,
    pub write_total_timeout_multiplier: u32,
    pub write_total_timeout_constant: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_CHARS：串口协议使用的特殊控制字符。
// 结构体 SerialChars：集中表达该模块中的相关数据和行为。
pub struct SerialChars {
    pub eof_char: u8,
    pub error_char: u8,
    pub break_char: u8,
    pub event_char: u8,
    pub xon_char: u8,
    pub xoff_char: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_HANDFLOW：硬件与软件流控配置。
// 结构体 SerialHandflow：集中表达该模块中的相关数据和行为。
pub struct SerialHandflow {
    pub control_handshake: u32,
    pub flow_replace: u32,
    pub xon_limit: i32,
    pub xoff_limit: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_QUEUE_SIZE：应用建议的收发队列容量。
// 结构体 SerialQueueSize：集中表达该模块中的相关数据和行为。
pub struct SerialQueueSize {
    pub in_size: u32,
    pub out_size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_STATUS：当前错误、阻塞原因和排队字节数。
// 结构体 SerialStatus：集中表达该模块中的相关数据和行为。
pub struct SerialStatus {
    pub errors: u32,
    pub hold_reasons: u32,
    pub amount_in_in_queue: u32,
    pub amount_in_out_queue: u32,
    pub eof_received: u8,
    pub wait_for_immediate: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_COMMPROP：向用户态报告的串口能力集合。
// 结构体 SerialCommProp：集中表达该模块中的相关数据和行为。
pub struct SerialCommProp {
    pub packet_length: u16,
    pub packet_version: u16,
    pub service_mask: u32,
    pub reserved1: u32,
    pub max_tx_queue: u32,
    pub max_rx_queue: u32,
    pub max_baud: u32,
    pub prov_sub_type: u32,
    pub prov_capabilities: u32,
    pub settable_params: u32,
    pub settable_baud: u32,
    pub settable_data: u16,
    pub settable_stop_parity: u16,
    pub current_tx_queue: u32,
    pub current_rx_queue: u32,
    pub prov_spec1: u32,
    pub prov_spec2: u32,
    pub prov_char: [u16; 1],
}

#[derive(Clone, Copy)]
/// 每个虚拟端口保存的可变串口配置。
// 结构体 SerialSettings：集中表达该模块中的相关数据和行为。
pub struct SerialSettings {
    pub baud: SerialBaudRate,
    pub line: SerialLineControl,
    pub timeouts: SerialTimeouts,
    pub chars: SerialChars,
    pub handflow: SerialHandflow,
    pub wait_mask: u32,
    pub dtr_rts: u32,
    pub break_on: u8,
}

impl SerialSettings {
    /// 返回 Windows 串口常用的 9600-8-N-1 初始配置。
    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
    pub const fn defaults() -> Self {
        Self {
            baud: SerialBaudRate { baud_rate: 9600 },
            line: SerialLineControl {
                stop_bits: 0,
                parity: 0,
                word_length: 8,
            },
            timeouts: SerialTimeouts {
                read_interval_timeout: 0,
                read_total_timeout_multiplier: 0,
                read_total_timeout_constant: 0,
                write_total_timeout_multiplier: 0,
                write_total_timeout_constant: 0,
            },
            chars: SerialChars {
                eof_char: 0,
                error_char: 0,
                break_char: 0,
                event_char: 0,
                xon_char: 0x11,
                xoff_char: 0x13,
            },
            handflow: SerialHandflow {
                control_handshake: 0,
                flow_replace: 0,
                xon_limit: 0,
                xoff_limit: 0,
            },
            wait_mask: 0,
            dtr_rts: SERIAL_DTR_STATE | SERIAL_RTS_STATE,
            break_on: 0,
        }
    }
}

// 编译期固定 FFI 结构大小，防止字段调整破坏 Windows 串口 ABI。
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<SerialBaudRate>() == 4);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<SerialLineControl>() == 3);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<SerialTimeouts>() == 20);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<SerialChars>() == 6);
// 常量或全局状态 _：保存当前处理步骤所需的中间值。
const _: () = assert!(core::mem::size_of::<SerialHandflow>() == 16);
