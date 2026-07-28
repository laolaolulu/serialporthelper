use std::{fmt, io};
use windows_sys::Win32::Foundation::GetLastError;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    UnsupportedPlatform,
    NotInstalled,
    ElevationCancelled,
    RebootRequired,
    TestSigningRequired,
    InstallFailed,
    ServiceStartFailed,
    DeviceOpenFailed,
    AbiMismatch,
    InvalidPort,
    DataChannelInUse,
    Protocol,
    Cancelled,
    Timeout,
    Native,
}

#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    message: String,
    win32_code: Option<u32>,
    source: Option<io::Error>,
}

impl Error {
    pub(crate) fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            win32_code: None,
            source: None,
        }
    }

    pub(crate) fn last(kind: ErrorKind, operation: &str) -> Self {
        let code = unsafe { GetLastError() };
        Self::win32(kind, operation, code)
    }

    pub(crate) fn win32(kind: ErrorKind, operation: &str, code: u32) -> Self {
        let source = io::Error::from_raw_os_error(code as i32);
        Self {
            kind,
            message: format!("{operation}: {source}"),
            win32_code: Some(code),
            source: Some(source),
        }
    }

    pub(crate) fn io(kind: ErrorKind, operation: &str, source: io::Error) -> Self {
        Self {
            kind,
            message: format!("{operation}: {source}"),
            win32_code: source.raw_os_error().map(|value| value as u32),
            source: Some(source),
        }
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
    pub fn win32_code(&self) -> Option<u32> {
        self.win32_code
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_ref().map(|value| value as _)
    }
}
