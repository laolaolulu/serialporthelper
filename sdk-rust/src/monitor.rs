//! 串口监控控制设备客户端与事件流读取。

use crate::{
    error::{Error, ErrorKind, Result},
    event::{Event, parse_events},
    native::*,
    wide,
};
use std::{
    collections::VecDeque,
    ffi::c_void,
    mem::zeroed,
    ptr::{null, null_mut},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{IO::*, Threading::*},
};

const DEVICE_PATH: &str = r"\\.\com-monitor";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortStatus {
    pub name: String,
    pub present: bool,
    pub monitoring: bool,
}

pub struct Monitor {
    handle: HANDLE,
    read_buffer_size: usize,
    pending: Mutex<VecDeque<Event>>,
}

unsafe impl Send for Monitor {}
unsafe impl Sync for Monitor {}

impl Monitor {
    pub(crate) fn open(read_buffer_size: usize) -> Result<Self> {
        if read_buffer_size < EVENT_HEADER_SIZE {
            return Err(Error::new(
                ErrorKind::Protocol,
                "monitor_read_buffer_size must be at least 112 bytes",
            ));
        }
        let path = wide(DEVICE_PATH);
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(Error::last(
                ErrorKind::DeviceOpenFailed,
                "CreateFileW(\\\\.\\com-monitor)",
            ));
        }

        Ok(Self {
            handle,
            read_buffer_size,
            pending: Mutex::new(VecDeque::new()),
        })
    }

    pub fn add_port(&self, name: &str) -> Result<()> {
        self.change_port(name, true)
    }

    pub fn remove_port(&self, name: &str) -> Result<()> {
        self.change_port(name, false)
    }

    pub fn query_ports(&self) -> Result<Vec<PortStatus>> {
        let mut output = vec![0u8; 8 + MAX_PORTS * 68];
        ioctl(self.handle, IOCTL_QUERY_PORTS, None, Some(&mut output))?;
        let count = u32::from_le_bytes(output[0..4].try_into().unwrap()) as usize;
        if count > MAX_PORTS {
            return Err(Error::new(ErrorKind::Protocol, "invalid port count"));
        }
        let mut result = Vec::with_capacity(count);
        for index in 0..count {
            let item = &output[8 + index * 68..8 + (index + 1) * 68];
            result.push(PortStatus {
                name: read_utf16(&item[..64])?.to_ascii_uppercase(),
                present: item[64] != 0,
                monitoring: item[65] != 0,
            });
        }
        Ok(result)
    }

    pub fn read_event(&self) -> Result<Event> {
        self.read_event_with(None, None)
    }

    pub fn read_event_timeout(&self, timeout: Duration) -> Result<Event> {
        self.read_event_with(Some(timeout), None)
    }

    pub fn read_event_cancellable(
        &self,
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Result<Event> {
        self.read_event_with(timeout, Some(cancelled))
    }

    pub fn events(&self) -> Events<'_> {
        Events { monitor: self }
    }

    fn change_port(&self, name: &str, add: bool) -> Result<()> {
        let normalized = normalize_port(name)?;
        let mut input = [0u8; PORT_NAME_CHARS * 2];
        for (index, character) in normalized.encode_utf16().enumerate() {
            input[index * 2..index * 2 + 2].copy_from_slice(&character.to_le_bytes());
        }
        ioctl(
            self.handle,
            if add {
                IOCTL_ADD_PORT
            } else {
                IOCTL_REMOVE_PORT
            },
            Some(&input),
            None,
        )
    }

    fn read_event_with(
        &self,
        timeout: Option<Duration>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<Event> {
        if let Some(value) = self.pending.lock().unwrap().pop_front() {
            return Ok(value);
        }
        let mut buffer = vec![0u8; self.read_buffer_size];
        let read = read_overlapped(self.handle, &mut buffer, timeout, cancelled)?;
        let mut parsed = parse_events(&buffer[..read])?;
        let first = parsed
            .pop_front()
            .ok_or_else(|| Error::new(ErrorKind::Protocol, "driver returned no event"))?;
        self.pending.lock().unwrap().append(&mut parsed);
        Ok(first)
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        unsafe {
            CancelIoEx(self.handle, null());
            CloseHandle(self.handle);
        }
    }
}

pub struct Events<'a> {
    monitor: &'a Monitor,
}

impl Iterator for Events<'_> {
    type Item = Result<Event>;

    fn next(&mut self) -> Option<Self::Item> {
        Some(self.monitor.read_event())
    }
}

pub(crate) fn ioctl(handle: HANDLE, code: u32, input: Option<&[u8]>, output: Option<&mut [u8]>) -> Result<()> {
    let event = unsafe { CreateEventW(null(), TRUE, FALSE, null()) };
    if event.is_null() {
        return Err(Error::last(ErrorKind::Native, "CreateEventW"));
    }
    let mut overlapped: OVERLAPPED = unsafe { zeroed() };
    overlapped.hEvent = event;
    let (input_pointer, input_len) = input
        .map(|value| (value.as_ptr().cast::<c_void>(), value.len() as u32))
        .unwrap_or((null(), 0));
    let (output_pointer, output_len) = output
        .map(|value| (value.as_mut_ptr().cast::<c_void>(), value.len() as u32))
        .unwrap_or((null_mut(), 0));
    let mut returned = 0u32;
    let success = unsafe {
        DeviceIoControl(
            handle,
            code,
            input_pointer,
            input_len,
            output_pointer,
            output_len,
            &mut returned,
            &mut overlapped,
        )
    };
    let result = if success == 0 {
        let error = unsafe { GetLastError() };
        if error != ERROR_IO_PENDING {
            Err(Error::win32(ErrorKind::Native, "DeviceIoControl", error))
        } else if unsafe { GetOverlappedResult(handle, &overlapped, &mut returned, TRUE) } == 0 {
            Err(Error::last(ErrorKind::Native, "GetOverlappedResult"))
        } else {
            Ok(())
        }
    } else {
        Ok(())
    };
    unsafe { CloseHandle(event) };
    result
}

pub(crate) fn read_overlapped(
    handle: HANDLE,
    buffer: &mut [u8],
    timeout: Option<Duration>,
    cancelled: Option<&AtomicBool>,
) -> Result<usize> {
    let event = unsafe { CreateEventW(null(), TRUE, FALSE, null()) };
    if event.is_null() {
        return Err(Error::last(ErrorKind::Native, "CreateEventW"));
    }
    let mut overlapped: OVERLAPPED = unsafe { zeroed() };
    overlapped.hEvent = event;
    let mut transferred = 0u32;
    let started = unsafe {
        ReadFile(
            handle,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
            &mut transferred,
            &mut overlapped,
        )
    };
    if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
        let error = Error::last(ErrorKind::Native, "ReadFile");
        unsafe { CloseHandle(event) };
        return Err(error);
    }

    let begin = Instant::now();
    loop {
        let wait = unsafe { WaitForSingleObject(event, 50) };
        if wait == WAIT_OBJECT_0 {
            break;
        }
        if wait == WAIT_FAILED {
            let error = Error::last(ErrorKind::Native, "WaitForSingleObject");
            unsafe { CloseHandle(event) };
            return Err(error);
        }
        let timed_out = timeout.is_some_and(|value| begin.elapsed() >= value);
        let is_cancelled = cancelled.is_some_and(|value| value.load(Ordering::Acquire));
        if timed_out || is_cancelled {
            unsafe {
                CancelIoEx(handle, &overlapped);
                GetOverlappedResult(handle, &overlapped, &mut transferred, TRUE);
                CloseHandle(event);
            }
            return Err(Error::new(
                if is_cancelled {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Timeout
                },
                if is_cancelled {
                    "event read cancelled"
                } else {
                    "event read timed out"
                },
            ));
        }
    }
    let success = unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, FALSE) };
    let result = if success == 0 {
        Err(Error::last(ErrorKind::Native, "GetOverlappedResult"))
    } else if transferred == 0 {
        Err(Error::new(
            ErrorKind::Protocol,
            "driver returned an empty event stream",
        ))
    } else {
        Ok(transferred as usize)
    };
    unsafe { CloseHandle(event) };
    result
}

fn normalize_port(name: &str) -> Result<String> {
    let value = name.to_ascii_uppercase();
    let Some(number) = value.strip_prefix("COM") else {
        return Err(Error::new(
            ErrorKind::InvalidPort,
            "port must be COM1 through COM256",
        ));
    };
    let index: u16 = number
        .parse()
        .map_err(|_| Error::new(ErrorKind::InvalidPort, "port must be COM1 through COM256"))?;
    if !(1..=256).contains(&index) || value != format!("COM{index}") {
        return Err(Error::new(
            ErrorKind::InvalidPort,
            "port must be COM1 through COM256",
        ));
    }
    Ok(value)
}

fn read_utf16(bytes: &[u8]) -> Result<String> {
    if !bytes.len().is_multiple_of(2) {
        return Err(Error::new(ErrorKind::Protocol, "unaligned UTF-16 field"));
    }
    let words: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|value| *value != 0)
        .collect();
    String::from_utf16(&words).map_err(|_| Error::new(ErrorKind::Protocol, "invalid UTF-16 field"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_valid_ports() {
        assert_eq!(normalize_port("com3").unwrap(), "COM3");
        assert_eq!(normalize_port("COM256").unwrap(), "COM256");
    }

    #[test]
    fn rejects_noncanonical_ports() {
        for value in ["COM0", "COM257", "COM03", "COM", "LPT1"] {
            assert!(normalize_port(value).is_err(), "{value}");
        }
    }
}
