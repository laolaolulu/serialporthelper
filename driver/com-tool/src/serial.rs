//! Layout-compatible subset of ntddser.h used by System.IO.Ports.

use com_abi::virtual_port::ctl_code;

pub const FILE_DEVICE_SERIAL_PORT: u32 = 0x001b;
const METHOD_BUFFERED: u32 = 0;
const FILE_ANY_ACCESS: u32 = 0;

const fn serial_ioctl(function: u32) -> u32 {
    ctl_code(
        FILE_DEVICE_SERIAL_PORT,
        function,
        METHOD_BUFFERED,
        FILE_ANY_ACCESS,
    )
}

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

pub const SERIAL_PURGE_TXABORT: u32 = 0x0000_0001;
pub const SERIAL_PURGE_RXABORT: u32 = 0x0000_0002;
pub const SERIAL_PURGE_TXCLEAR: u32 = 0x0000_0004;
pub const SERIAL_PURGE_RXCLEAR: u32 = 0x0000_0008;
pub const SERIAL_EV_RXCHAR: u32 = 0x0000_0001;
pub const SERIAL_EV_TXEMPTY: u32 = 0x0000_0004;
pub const SERIAL_DTR_STATE: u32 = 0x0000_0001;
pub const SERIAL_RTS_STATE: u32 = 0x0000_0002;
pub const SERIAL_MSR_CTS: u32 = 0x10;
pub const SERIAL_MSR_DSR: u32 = 0x20;
pub const SERIAL_MSR_DCD: u32 = 0x80;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SerialBaudRate {
    pub baud_rate: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SerialLineControl {
    pub stop_bits: u8,
    pub parity: u8,
    pub word_length: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SerialTimeouts {
    pub read_interval_timeout: u32,
    pub read_total_timeout_multiplier: u32,
    pub read_total_timeout_constant: u32,
    pub write_total_timeout_multiplier: u32,
    pub write_total_timeout_constant: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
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
pub struct SerialHandflow {
    pub control_handshake: u32,
    pub flow_replace: u32,
    pub xon_limit: i32,
    pub xoff_limit: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SerialQueueSize {
    pub in_size: u32,
    pub out_size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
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

const _: () = assert!(core::mem::size_of::<SerialBaudRate>() == 4);
const _: () = assert!(core::mem::size_of::<SerialLineControl>() == 3);
const _: () = assert!(core::mem::size_of::<SerialTimeouts>() == 20);
const _: () = assert!(core::mem::size_of::<SerialChars>() == 6);
const _: () = assert!(core::mem::size_of::<SerialHandflow>() == 16);
