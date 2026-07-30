//! 模块职责：定义 Rust SDK 对外暴露的错误分类、错误值及原生错误转换。

use std::{fmt, io};
use windows_sys::Win32::Foundation::GetLastError;

// 类型别名 Result：集中表达该模块中的相关数据和行为。
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// 枚举 ErrorKind：集中表达该模块中的相关数据和行为。
pub enum ErrorKind {
    UnsupportedPlatform,
    NotInstalled,
    ElevationCancelled,
    RebootRequired,
    TestSigningRequired,
    InstallFailed,
    ServiceStartFailed,
    DeviceOpenFailed,
    InvalidPort,
    DataChannelInUse,
    Protocol,
    Cancelled,
    Timeout,
    Native,
}

#[derive(Debug)]
// 结构体 Error：集中表达该模块中的相关数据和行为。
pub struct Error {
    kind: ErrorKind,
    message: String,
    win32_code: Option<u32>,
    source: Option<io::Error>,
}

impl Error {
    // 函数 new：构造并返回默认状态。
    pub(crate) fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            win32_code: None,
            source: None,
        }
    }

    // 函数 last：封装对应处理步骤，并集中管理其状态与错误边界。
    pub(crate) fn last(kind: ErrorKind, operation: &str) -> Self {
        // 局部变量 code：保存操作返回的状态码或结果。
        let code = unsafe { GetLastError() };
        Self::win32(kind, operation, code)
    }

    // 函数 win32：封装对应处理步骤，并集中管理其状态与错误边界。
    pub(crate) fn win32(kind: ErrorKind, operation: &str, code: u32) -> Self {
        // 局部变量 source：保存当前处理步骤所需的中间值。
        let source = io::Error::from_raw_os_error(code as i32);
        Self {
            kind,
            message: format!("{operation}: {source}"),
            win32_code: Some(code),
            source: Some(source),
        }
    }

    // 函数 io：封装对应处理步骤，并集中管理其状态与错误边界。
    pub(crate) fn io(kind: ErrorKind, operation: &str, source: io::Error) -> Self {
        Self {
            kind,
            message: format!("{operation}: {source}"),
            win32_code: source.raw_os_error().map(|value| value as u32),
            source: Some(source),
        }
    }

    // 函数 kind：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
    // 函数 win32_code：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn win32_code(&self) -> Option<u32> {
        self.win32_code
    }
}

impl fmt::Display for Error {
    // 函数 fmt：封装对应处理步骤，并集中管理其状态与错误边界。
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Error {
    // 函数 source：封装对应处理步骤，并集中管理其状态与错误边界。
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_ref().map(|value| value as _)
    }
}
