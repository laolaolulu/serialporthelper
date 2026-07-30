//! `System.IO.Ports` 所需的 `ntddser.h` 布局兼容子集。

use com_abi::ctl_code;

/// Windows 串口设备类型编号。
pub const FILE_DEVICE_SERIAL_PORT: u32 = 0x001b;
/// 标准串口 IOCTL 不额外限制句柄访问掩码。
const FILE_ANY_ACCESS: u32 = 0;

/// 按 Windows CTL_CODE 规则构造一个串口 IOCTL。
const fn serial_ioctl(function: u32) -> u32 {
    ctl_code(FILE_DEVICE_SERIAL_PORT, function, FILE_ANY_ACCESS)
}

// 以下编号必须与 ntddser.h 保持一致，分别覆盖参数设置、状态查询和等待事件。
pub const IOCTL_SERIAL_SET_BAUD_RATE: u32 = serial_ioctl(1);
pub const IOCTL_SERIAL_SET_QUEUE_SIZE: u32 = serial_ioctl(2);
pub const IOCTL_SERIAL_SET_LINE_CONTROL: u32 = serial_ioctl(3);
pub const IOCTL_SERIAL_SET_BREAK_ON: u32 = serial_ioctl(4);
pub const IOCTL_SERIAL_SET_BREAK_OFF: u32 = serial_ioctl(5);
pub const IOCTL_SERIAL_IMMEDIATE_CHAR: u32 = serial_ioctl(6);
pub const IOCTL_SERIAL_SET_TIMEOUTS: u32 = serial_ioctl(7);
pub const IOCTL_SERIAL_GET_TIMEOUTS: u32 = serial_ioctl(8);
pub const IOCTL_SERIAL_SET_DTR: u32 = serial_ioctl(9);
pub const IOCTL_SERIAL_CLR_DTR: u32 = serial_ioctl(10);
pub const IOCTL_SERIAL_RESET_DEVICE: u32 = serial_ioctl(11);
pub const IOCTL_SERIAL_SET_RTS: u32 = serial_ioctl(12);
pub const IOCTL_SERIAL_CLR_RTS: u32 = serial_ioctl(13);
pub const IOCTL_SERIAL_SET_XOFF: u32 = serial_ioctl(14);
pub const IOCTL_SERIAL_SET_XON: u32 = serial_ioctl(15);
pub const IOCTL_SERIAL_GET_WAIT_MASK: u32 = serial_ioctl(16);
pub const IOCTL_SERIAL_SET_WAIT_MASK: u32 = serial_ioctl(17);
pub const IOCTL_SERIAL_WAIT_ON_MASK: u32 = serial_ioctl(18);
pub const IOCTL_SERIAL_PURGE: u32 = serial_ioctl(19);
pub const IOCTL_SERIAL_GET_BAUD_RATE: u32 = serial_ioctl(20);
pub const IOCTL_SERIAL_GET_LINE_CONTROL: u32 = serial_ioctl(21);
pub const IOCTL_SERIAL_GET_CHARS: u32 = serial_ioctl(22);
pub const IOCTL_SERIAL_SET_CHARS: u32 = serial_ioctl(23);
pub const IOCTL_SERIAL_GET_HANDFLOW: u32 = serial_ioctl(24);
pub const IOCTL_SERIAL_SET_HANDFLOW: u32 = serial_ioctl(25);
pub const IOCTL_SERIAL_GET_MODEMSTATUS: u32 = serial_ioctl(26);
pub const IOCTL_SERIAL_GET_COMMSTATUS: u32 = serial_ioctl(27);
pub const IOCTL_SERIAL_GET_PROPERTIES: u32 = serial_ioctl(29);
pub const IOCTL_SERIAL_GET_DTRRTS: u32 = serial_ioctl(30);

// 清理掩码：终止或清空发送/接收方向的挂起操作。
pub const SERIAL_PURGE_TXABORT: u32 = 0x0000_0001;
pub const SERIAL_PURGE_RXABORT: u32 = 0x0000_0002;
pub const SERIAL_PURGE_TXCLEAR: u32 = 0x0000_0004;
pub const SERIAL_PURGE_RXCLEAR: u32 = 0x0000_0008;
// 等待事件、DTR/RTS 输出状态及模拟调制解调器输入状态。
pub const SERIAL_EV_RXCHAR: u32 = 0x0000_0001;
pub const SERIAL_EV_TXEMPTY: u32 = 0x0000_0004;
pub const SERIAL_DTR_STATE: u32 = 0x0000_0001;
pub const SERIAL_RTS_STATE: u32 = 0x0000_0002;
pub const SERIAL_MSR_CTS: u32 = 0x10;
pub const SERIAL_MSR_DSR: u32 = 0x20;
pub const SERIAL_MSR_DCD: u32 = 0x80;

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_BAUD_RATE：当前波特率。
pub struct SerialBaudRate {
    /// 每秒传输的符号数；虚拟端口只保存该值，不模拟物理速率。
    pub baud_rate: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_LINE_CONTROL：数据位、校验和停止位设置。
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
pub struct SerialHandflow {
    pub control_handshake: u32,
    pub flow_replace: u32,
    pub xon_limit: i32,
    pub xoff_limit: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_QUEUE_SIZE：应用建议的收发队列容量。
pub struct SerialQueueSize {
    pub in_size: u32,
    pub out_size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
/// SERIAL_STATUS：当前错误、阻塞原因和排队字节数。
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
const _: () = assert!(core::mem::size_of::<SerialBaudRate>() == 4);
const _: () = assert!(core::mem::size_of::<SerialLineControl>() == 3);
const _: () = assert!(core::mem::size_of::<SerialTimeouts>() == 20);
const _: () = assert!(core::mem::size_of::<SerialChars>() == 6);
const _: () = assert!(core::mem::size_of::<SerialHandflow>() == 16);
