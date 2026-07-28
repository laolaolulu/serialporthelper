use crate::{
    error::{Error, ErrorKind, Result},
    native::{ABI_VERSION, EVENT_HEADER_SIZE, EVENT_MAGIC, PORT_NAME_CHARS},
    read_utf16,
};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Transmit,
    Receive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventFlags(u32);

impl EventFlags {
    pub const TRUNCATED: Self = Self(1);
    pub const READER_OVERFLOW: Self = Self(2);
    pub fn bits(self) -> u32 {
        self.0
    }
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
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

pub(crate) fn parse_events(input: &[u8]) -> Result<VecDeque<Event>> {
    let mut result = VecDeque::new();
    let mut offset = 0usize;
    while offset < input.len() {
        let remaining = &input[offset..];
        if remaining.len() < EVENT_HEADER_SIZE {
            return Err(protocol("short event header"));
        }
        let magic = u32::from_le_bytes(remaining[0..4].try_into().unwrap());
        let abi = u16::from_le_bytes(remaining[4..6].try_into().unwrap());
        let header_size = u16::from_le_bytes(remaining[6..8].try_into().unwrap()) as usize;
        let record_size = u32::from_le_bytes(remaining[8..12].try_into().unwrap()) as usize;
        let payload_size = u32::from_le_bytes(remaining[44..48].try_into().unwrap()) as usize;
        if magic != EVENT_MAGIC
            || abi != ABI_VERSION
            || header_size != EVENT_HEADER_SIZE
            || record_size < EVENT_HEADER_SIZE
            || record_size > remaining.len()
            || payload_size > record_size - header_size
        {
            return Err(protocol(format!("invalid event frame at offset {offset}")));
        }
        let direction = match remaining[36] {
            1 => Direction::Transmit,
            2 => Direction::Receive,
            _ => return Err(protocol(format!("invalid direction at offset {offset}"))),
        };
        result.push_back(Event {
            sequence: u64::from_le_bytes(remaining[16..24].try_into().unwrap()),
            timestamp_qpc: i64::from_le_bytes(remaining[24..32].try_into().unwrap()),
            process_id: u32::from_le_bytes(remaining[32..36].try_into().unwrap()),
            direction,
            status: i32::from_le_bytes(remaining[40..44].try_into().unwrap()),
            flags: EventFlags(u32::from_le_bytes(remaining[12..16].try_into().unwrap())),
            original_size: u32::from_le_bytes(remaining[48..52].try_into().unwrap()),
            port_name: read_utf16(&remaining[52..52 + PORT_NAME_CHARS * 2])?,
            payload: remaining[header_size..header_size + payload_size].to_vec(),
        });
        offset += record_size;
    }
    Ok(result)
}

fn protocol(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Protocol, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(payload: &[u8]) -> Vec<u8> {
        let record_size = EVENT_HEADER_SIZE + payload.len();
        let mut value = vec![0u8; record_size];
        value[0..4].copy_from_slice(&EVENT_MAGIC.to_le_bytes());
        value[4..6].copy_from_slice(&ABI_VERSION.to_le_bytes());
        value[6..8].copy_from_slice(&(EVENT_HEADER_SIZE as u16).to_le_bytes());
        value[8..12].copy_from_slice(&(record_size as u32).to_le_bytes());
        value[16..24].copy_from_slice(&7u64.to_le_bytes());
        value[36] = 1;
        value[44..48].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        value[48..52].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        for (index, unit) in "COM3".encode_utf16().enumerate() {
            value[52 + index * 2..54 + index * 2].copy_from_slice(&unit.to_le_bytes());
        }
        value[EVENT_HEADER_SIZE..].copy_from_slice(payload);
        value
    }

    #[test]
    fn parses_multiple_frames() {
        let mut bytes = frame(&[1, 2]);
        bytes.extend(frame(&[3]));
        let events = parse_events(&bytes).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].port_name, "COM3");
        assert_eq!(events[0].payload, [1, 2]);
    }

    #[test]
    fn rejects_short_and_invalid_frames() {
        assert!(parse_events(&[0; 10]).is_err());
        let mut bytes = frame(&[]);
        bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_events(&bytes).is_err());
    }
}
