//! 模块职责：定义监控事件模型并解析驱动返回的二进制事件记录。

use crate::{
    error::{Error, ErrorKind, Result},
    native::{EVENT_HEADER_SIZE, EVENT_MAGIC, PORT_NAME_CHARS},
    read_utf16,
};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// 枚举 Direction：集中表达该模块中的相关数据和行为。
pub enum Direction {
    Transmit,
    Receive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// 结构体 EventFlags：集中表达该模块中的相关数据和行为。
pub struct EventFlags(u32);

impl EventFlags {
    // 常量或全局状态 TRUNCATED：保存当前处理步骤所需的中间值。
    pub const TRUNCATED: Self = Self(1);
    // 常量或全局状态 READER_OVERFLOW：保存当前处理步骤所需的中间值。
    pub const READER_OVERFLOW: Self = Self(2);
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
// 结构体 Event：集中表达该模块中的相关数据和行为。
pub struct Event {
    pub sequence: u64,
    pub timestamp_qpc: i64,
    pub process_id: u32,
    pub direction: Direction,
    pub status: i32,
    pub flags: EventFlags,
    pub original_size: u32,
    pub port_name: String,
    pub payload: Vec<u8>,
}

// 函数 parse_events：读取并解析输入数据，返回校验后的结果。
pub(crate) fn parse_events(input: &[u8]) -> Result<VecDeque<Event>> {
    // 局部变量 result：保存操作返回的状态码或结果。
    let mut result = VecDeque::new();
    // 局部变量 offset：保存当前对象的编号、位置或唯一标识。
    let mut offset = 0usize;
    while offset < input.len() {
        // 局部变量 remaining：保存当前处理步骤所需的中间值。
        let remaining = &input[offset..];
        if remaining.len() < EVENT_HEADER_SIZE {
            return Err(protocol("short event header"));
        }
        // 局部变量 magic：保存当前处理步骤所需的中间值。
        let magic = u32::from_le_bytes(remaining[0..4].try_into().unwrap());
        // 局部变量 record_size：保存长度、数量或容量限制。
        let record_size = u32::from_le_bytes(remaining[4..8].try_into().unwrap()) as usize;
        // 局部变量 payload_size：保存长度、数量或容量限制。
        let payload_size = u32::from_le_bytes(remaining[36..40].try_into().unwrap()) as usize;
        if magic != EVENT_MAGIC
            || record_size < EVENT_HEADER_SIZE
            || record_size > remaining.len()
            || payload_size > record_size - EVENT_HEADER_SIZE
        {
            return Err(protocol(format!("invalid event frame at offset {offset}")));
        }
        // 局部变量 direction：保存当前处理步骤所需的中间值。
        let direction = match remaining[44] {
            1 => Direction::Transmit,
            2 => Direction::Receive,
            _ => return Err(protocol(format!("invalid direction at offset {offset}"))),
        };
        result.push_back(Event {
            sequence: u64::from_le_bytes(remaining[16..24].try_into().unwrap()),
            timestamp_qpc: i64::from_le_bytes(remaining[24..32].try_into().unwrap()),
            process_id: u32::from_le_bytes(remaining[12..16].try_into().unwrap()),
            direction,
            status: i32::from_le_bytes(remaining[32..36].try_into().unwrap()),
            flags: EventFlags(u32::from_le_bytes(remaining[8..12].try_into().unwrap())),
            original_size: u32::from_le_bytes(remaining[40..44].try_into().unwrap()),
            port_name: read_utf16(&remaining[48..48 + PORT_NAME_CHARS * 2])?,
            payload: remaining[EVENT_HEADER_SIZE..EVENT_HEADER_SIZE + payload_size].to_vec(),
        });
        offset += record_size;
    }
    Ok(result)
}

// 函数 protocol：封装对应处理步骤，并集中管理其状态与错误边界。
fn protocol(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Protocol, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 函数 frame：封装对应处理步骤，并集中管理其状态与错误边界。
    fn frame(payload: &[u8]) -> Vec<u8> {
        // 局部变量 record_size：保存长度、数量或容量限制。
        let record_size = EVENT_HEADER_SIZE + payload.len();
        // 局部变量 value：保存名称、路径或文本配置值。
        let mut value = vec![0u8; record_size];
        value[0..4].copy_from_slice(&EVENT_MAGIC.to_le_bytes());
        value[4..8].copy_from_slice(&(record_size as u32).to_le_bytes());
        value[16..24].copy_from_slice(&7u64.to_le_bytes());
        value[36..40].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        value[40..44].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        value[44] = 1;
        for (index, unit) in "COM3".encode_utf16().enumerate() {
            value[48 + index * 2..50 + index * 2].copy_from_slice(&unit.to_le_bytes());
        }
        value[EVENT_HEADER_SIZE..].copy_from_slice(payload);
        value
    }

    #[test]
    // 函数 parses_multiple_frames：读取并解析输入数据，返回校验后的结果。
    fn parses_multiple_frames() {
        // 局部变量 bytes：保存当前处理的二进制数据或缓冲区。
        let mut bytes = frame(&[1, 2]);
        bytes.extend(frame(&[3]));
        // 局部变量 events：保存当前处理步骤所需的中间值。
        let events = parse_events(&bytes).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].port_name, "COM3");
        assert_eq!(events[0].payload, [1, 2]);
    }

    #[test]
    // 函数 rejects_short_and_invalid_frames：封装对应处理步骤，并集中管理其状态与错误边界。
    fn rejects_short_and_invalid_frames() {
        assert!(parse_events(&[0; 10]).is_err());
        // 局部变量 bytes：保存当前处理的二进制数据或缓冲区。
        let mut bytes = frame(&[]);
        bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_events(&bytes).is_err());
    }
}
