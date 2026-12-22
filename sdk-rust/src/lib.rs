//! 模块职责：提供 Rust SDK 会话初始化、驱动安装、监控控制和事件读取入口。

#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("laolaolulu-serialport supports Windows x64 targets only");

mod error;
mod event;
mod native;
mod virtual_port;

pub use error::{Error, ErrorKind, Result};
pub use event::{Direction, Event, EventFlags};
pub use virtual_port::{
    FrameChannel, MessageChannel, VirtualFrame, VirtualFrameFlags, VirtualMessage, VirtualPortInfo,
    VirtualPortState, VirtualPorts,
};

use event::parse_events;
use native::*;
use std::{
    collections::VecDeque,
    ffi::{OsStr, c_void},
    fs,
    mem::{size_of, zeroed},
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{IO::*, Registry::*, Services::*, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
};

// 常量或全局状态 SERVICE_NAME：保存名称、路径或文本配置值。
const SERVICE_NAME: &str = "com-tool";
// 常量或全局状态 DEVICE_PATH：保存名称、路径或文本配置值。
const DEVICE_PATH: &str = r"\\.\com-monitor";
// 常量或全局状态 CLASS_KEY：保存名称、路径或文本配置值。
const CLASS_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}";
const VIRTUAL_BUS_ID: &str = r"ROOT\COMVIRTUAL_BUS";

#[derive(Debug, Clone)]
// 结构体 Options：集中表达该模块中的相关数据和行为。
pub struct Options {
    pub initialization_timeout: Duration,
    pub service_start_timeout: Duration,
    pub monitor_read_buffer_size: usize,
    pub virtual_read_buffer_size: usize,
    pub auto_install: bool,
    pub force_reinstall: bool,
}

impl Default for Options {
    // 函数 default：构造并返回默认状态。
    fn default() -> Self {
        Self {
            initialization_timeout: Duration::from_secs(30),
            service_start_timeout: Duration::from_secs(15),
            monitor_read_buffer_size: 64 * 1024,
            virtual_read_buffer_size: 64 * 1024,
            auto_install: true,
            force_reinstall: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
// 结构体 PortStatus：集中表达该模块中的相关数据和行为。
pub struct PortStatus {
    pub name: String,
    pub present: bool,
    pub monitoring: bool,
}

// 结构体 Session：集中表达该模块中的相关数据和行为。
pub struct Session {
    monitor: Monitor,
    virtual_ports: VirtualPorts,
    installation_changed: bool,
    restart_required: bool,
}

impl Session {
    // 函数 initialize：初始化所需资源和运行状态。
    pub fn initialize(options: Options) -> Result<Self> {
        // 局部变量 _guard：保存当前处理步骤所需的中间值。
        let _guard = NamedMutex::acquire(
            r"Global\laolaolulu.serialport.Initialize",
            options.initialization_timeout,
        )?;
        // 局部变量 installation_changed：记录对应条件或生命周期状态。
        let mut installation_changed = false;
        // 局部变量 restart_required：记录对应条件或生命周期状态。
        let mut restart_required = false;
        if !installation_complete()? || options.force_reinstall {
            if !options.auto_install {
                return Err(Error::new(
                    ErrorKind::NotInstalled,
                    "the complete laolaolulu.serialport driver suite is not installed",
                ));
            }
            // 局部变量 exit_code：保存操作返回的状态码或结果。
            let exit_code = install_elevated(options.force_reinstall)?;
            if exit_code == 1223 {
                return Err(Error::new(ErrorKind::ElevationCancelled, "Installation cancelled"));
            }
            if exit_code == 3010 && !installation_complete()? {
                return Err(Error::new(ErrorKind::RebootRequired, "Restart Windows to continue installation"));
            }
            if exit_code == 3011 {
                return Err(Error::new(
                    ErrorKind::TestSigningRequired,
                    "Run install.cmd to enable Test Signing, restart Windows, then run install.cmd again",
                ));
            }
            if exit_code != 0 && exit_code != 3010 {
                return Err(Error::new(
                    ErrorKind::InstallFailed,
                    format!("unified driver installer exited with code {exit_code}"),
                ));
            }
            installation_changed = true;
            restart_required = exit_code == 3010;
            if !installation_complete()? {
                return Err(Error::new(
                    ErrorKind::InstallFailed,
                    "installer exited without producing a complete driver suite",
                ));
            }
        }

        ensure_service_running(options.service_start_timeout)?;
        // 局部变量 monitor：保存当前处理步骤所需的中间值。
        let monitor = Monitor::open(options.monitor_read_buffer_size)?;
        // 局部变量 virtual_ports：保存当前处理步骤所需的中间值。
        let virtual_ports = match VirtualPorts::open(options.virtual_read_buffer_size) {
            Ok(value) => value,
            Err(error) => {
                drop(monitor);
                return Err(error);
            }
        };
        Ok(Self {
            monitor,
            virtual_ports,
            installation_changed,
            restart_required,
        })
    }

    // 函数 monitor：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn monitor(&self) -> &Monitor {
        &self.monitor
    }

    // 函数 virtual_ports：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn virtual_ports(&self) -> &VirtualPorts {
        &self.virtual_ports
    }

    // 函数 installation_changed：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn installation_changed(&self) -> bool {
        self.installation_changed
    }

    // 函数 restart_required：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn restart_required(&self) -> bool {
        self.restart_required
    }
}

// 结构体 Monitor：集中表达该模块中的相关数据和行为。
pub struct Monitor {
    handle: HANDLE,
    read_buffer_size: usize,
    pending: Mutex<VecDeque<Event>>,
}

unsafe impl Send for Monitor {}
unsafe impl Sync for Monitor {}

impl Monitor {
    // 函数 open：打开对应设备或系统资源并返回受管句柄。
    fn open(read_buffer_size: usize) -> Result<Self> {
        if read_buffer_size < EVENT_HEADER_SIZE {
            return Err(Error::new(
                ErrorKind::Protocol,
                "monitor_read_buffer_size must be at least 112 bytes",
            ));
        }
        // 局部变量 path：保存名称、路径或文本配置值。
        let path = wide(DEVICE_PATH);
        // 局部变量 handle：保存对应的系统资源或同步对象句柄。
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

    // 函数 add_port：添加并登记指定对象。
    pub fn add_port(&self, name: &str) -> Result<()> {
        self.change_port(name, true)
    }

    // 函数 remove_port：移除指定对象并清理关联状态。
    pub fn remove_port(&self, name: &str) -> Result<()> {
        self.change_port(name, false)
    }

    // 函数 query_ports：查询并返回对应状态或标识值。
    pub fn query_ports(&self) -> Result<Vec<PortStatus>> {
        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        let mut output = vec![0u8; 8 + MAX_PORTS * 68];
        ioctl(self.handle, IOCTL_QUERY_PORTS, None, Some(&mut output))?;
        // 局部变量 count：保存长度、数量或容量限制。
        let count = u32::from_le_bytes(output[0..4].try_into().unwrap()) as usize;
        if count > MAX_PORTS {
            return Err(Error::new(ErrorKind::Protocol, "invalid port count"));
        }
        // 局部变量 result：保存操作返回的状态码或结果。
        let mut result = Vec::with_capacity(count);
        for index in 0..count {
            // 局部变量 item：保存当前处理步骤所需的中间值。
            let item = &output[8 + index * 68..8 + (index + 1) * 68];
            result.push(PortStatus {
                name: read_utf16(&item[..64])?.to_ascii_uppercase(),
                present: item[64] != 0,
                monitoring: item[65] != 0,
            });
        }
        Ok(result)
    }

    // 函数 read_event：读取并解析输入数据，返回校验后的结果。
    pub fn read_event(&self) -> Result<Event> {
        self.read_event_with(None, None)
    }

    // 函数 read_event_timeout：读取并解析输入数据，返回校验后的结果。
    pub fn read_event_timeout(&self, timeout: Duration) -> Result<Event> {
        self.read_event_with(Some(timeout), None)
    }

    // 函数 read_event_cancellable：读取并解析输入数据，返回校验后的结果。
    pub fn read_event_cancellable(
        &self,
        timeout: Option<Duration>,
        cancelled: &AtomicBool,
    ) -> Result<Event> {
        self.read_event_with(timeout, Some(cancelled))
    }

    // 函数 events：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn events(&self) -> Events<'_> {
        Events { monitor: self }
    }

    // 函数 change_port：更新对应配置或运行状态。
    fn change_port(&self, name: &str, add: bool) -> Result<()> {
        // 局部变量 normalized：保存当前处理步骤所需的中间值。
        let normalized = normalize_port(name)?;
        // 局部变量 input：保存当前处理的二进制数据或缓冲区。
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

    // 函数 read_event_with：读取并解析输入数据，返回校验后的结果。
    fn read_event_with(
        &self,
        timeout: Option<Duration>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<Event> {
        if let Some(value) = self.pending.lock().unwrap().pop_front() {
            return Ok(value);
        }
        // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
        let mut buffer = vec![0u8; self.read_buffer_size];
        // 局部变量 read：保存当前处理步骤所需的中间值。
        let read = read_overlapped(self.handle, &mut buffer, timeout, cancelled)?;
        // 局部变量 parsed：保存当前处理步骤所需的中间值。
        let mut parsed = parse_events(&buffer[..read])?;
        // 局部变量 first：保存当前处理步骤所需的中间值。
        let first = parsed
            .pop_front()
            .ok_or_else(|| Error::new(ErrorKind::Protocol, "driver returned no event"))?;
        self.pending.lock().unwrap().append(&mut parsed);
        Ok(first)
    }
}

impl Drop for Monitor {
    // 函数 drop：释放持有的句柄、内存或同步资源。
    fn drop(&mut self) {
        unsafe {
            CancelIoEx(self.handle, null());
            CloseHandle(self.handle);
        }
    }
}

// 结构体 Events：集中表达该模块中的相关数据和行为。
pub struct Events<'a> {
    monitor: &'a Monitor,
}

impl Iterator for Events<'_> {
    // 类型别名 Item：集中表达该模块中的相关数据和行为。
    type Item = Result<Event>;

    // 函数 next：封装对应处理步骤，并集中管理其状态与错误边界。
    fn next(&mut self) -> Option<Self::Item> {
        Some(self.monitor.read_event())
    }
}

// 函数 ioctl：封装对应处理步骤，并集中管理其状态与错误边界。
fn ioctl(handle: HANDLE, code: u32, input: Option<&[u8]>, output: Option<&mut [u8]>) -> Result<()> {
    // 局部变量 event：保存对应的系统资源或同步对象句柄。
    let event = unsafe { CreateEventW(null(), TRUE, FALSE, null()) };
    if event.is_null() {
        return Err(Error::last(ErrorKind::Native, "CreateEventW"));
    }
    // 局部变量 overlapped：保存当前处理步骤所需的中间值。
    let mut overlapped: OVERLAPPED = unsafe { zeroed() };
    overlapped.hEvent = event;
    // 局部变量 input_pointer、input_len：分别保存本次解构得到的关联结果。
    let (input_pointer, input_len) = input
        .map(|value| (value.as_ptr().cast::<c_void>(), value.len() as u32))
        .unwrap_or((null(), 0));
    // 局部变量 output_pointer、output_len：分别保存本次解构得到的关联结果。
    let (output_pointer, output_len) = output
        .map(|value| (value.as_mut_ptr().cast::<c_void>(), value.len() as u32))
        .unwrap_or((null_mut(), 0));
    // 局部变量 returned：保存当前处理步骤所需的中间值。
    let mut returned = 0u32;
    // 局部变量 success：保存当前处理步骤所需的中间值。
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
    // 局部变量 result：保存操作返回的状态码或结果。
    let result = if success == 0 {
        // 局部变量 error：保存操作返回的状态码或结果。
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

// 函数 read_overlapped：读取并解析输入数据，返回校验后的结果。
fn read_overlapped(
    handle: HANDLE,
    buffer: &mut [u8],
    timeout: Option<Duration>,
    cancelled: Option<&AtomicBool>,
) -> Result<usize> {
    // 局部变量 event：保存对应的系统资源或同步对象句柄。
    let event = unsafe { CreateEventW(null(), TRUE, FALSE, null()) };
    if event.is_null() {
        return Err(Error::last(ErrorKind::Native, "CreateEventW"));
    }
    // 局部变量 overlapped：保存当前处理步骤所需的中间值。
    let mut overlapped: OVERLAPPED = unsafe { zeroed() };
    overlapped.hEvent = event;
    // 局部变量 transferred：保存当前处理步骤所需的中间值。
    let mut transferred = 0u32;
    // 局部变量 started：保存当前处理步骤所需的中间值。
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
        // 局部变量 error：保存操作返回的状态码或结果。
        let error = Error::last(ErrorKind::Native, "ReadFile");
        unsafe { CloseHandle(event) };
        return Err(error);
    }

    // 局部变量 begin：保存当前处理步骤所需的中间值。
    let begin = Instant::now();
    loop {
        // 局部变量 wait：保存当前处理步骤所需的中间值。
        let wait = unsafe { WaitForSingleObject(event, 50) };
        if wait == WAIT_OBJECT_0 {
            break;
        }
        if wait == WAIT_FAILED {
            // 局部变量 error：保存操作返回的状态码或结果。
            let error = Error::last(ErrorKind::Native, "WaitForSingleObject");
            unsafe { CloseHandle(event) };
            return Err(error);
        }
        // 局部变量 timed_out：保存当前处理步骤所需的中间值。
        let timed_out = timeout.is_some_and(|value| begin.elapsed() >= value);
        // 局部变量 is_cancelled：保存当前处理步骤所需的中间值。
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
    // 局部变量 success：保存当前处理步骤所需的中间值。
    let success = unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, FALSE) };
    // 局部变量 result：保存操作返回的状态码或结果。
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

// 函数 normalize_port：封装对应处理步骤，并集中管理其状态与错误边界。
fn normalize_port(name: &str) -> Result<String> {
    // 局部变量 value：保存名称、路径或文本配置值。
    let value = name.to_ascii_uppercase();
    // 局部变量 number：保存当前对象的编号、位置或唯一标识。
    let Some(number) = value.strip_prefix("COM") else {
        return Err(Error::new(
            ErrorKind::InvalidPort,
            "port must be COM1 through COM256",
        ));
    };
    // 局部变量 index：保存当前对象的编号、位置或唯一标识。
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

// 函数 installation_complete：封装对应处理步骤，并集中管理其状态与错误边界。
fn installation_complete() -> Result<bool> {
    Ok(service_exists(SERVICE_NAME)?
        && upper_filters_contains_service()?
        && virtual_bus_present()?)
}

// 函数 service_exists：封装对应处理步骤，并集中管理其状态与错误边界。
fn service_exists(service_name: &str) -> Result<bool> {
    // 局部变量 manager：保存对应的系统资源或同步对象句柄。
    let manager = ScHandle::manager()?;
    // 局部变量 name：保存名称、路径或文本配置值。
    let name = wide(service_name);
    // 局部变量 service：保存对应的系统资源或同步对象句柄。
    let service = unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_STATUS) };
    if service.is_null() {
        // 局部变量 error：保存操作返回的状态码或结果。
        let error = unsafe { GetLastError() };
        return if error == ERROR_SERVICE_DOES_NOT_EXIST {
            Ok(false)
        } else {
            Err(Error::win32(ErrorKind::Native, "OpenServiceW", error))
        };
    }
    unsafe { CloseServiceHandle(service) };
    Ok(true)
}

// Windows generates the instance path independently of the INF hardware ID.
fn virtual_bus_present() -> Result<bool> {
    let ids = present_device_ids(SERVICE_NAME)?;
    for id in ids.split(|c| *c == 0).take_while(|id| !id.is_empty()) {
        let path = wide(&format!(
            r"SYSTEM\CurrentControlSet\Enum\{}",
            String::from_utf16_lossy(id)
        ));
        let mut hardware = vec![0u16; 4096];
        let mut bytes = (hardware.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                path.as_ptr(),
                wide("HardwareID").as_ptr(),
                RRF_RT_REG_MULTI_SZ,
                null_mut(),
                hardware.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status == ERROR_SUCCESS && matches_bus(&hardware[..bytes as usize / 2]) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn present_device_ids(service_name: &str) -> Result<Vec<u16>> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    let service = wide(service_name);
    let flags = CM_GETIDLIST_FILTER_SERVICE | CM_GETIDLIST_FILTER_PRESENT;
    for _ in 0..3 {
        let mut size = 0;
        let status = unsafe { CM_Get_Device_ID_List_SizeW(&mut size, service.as_ptr(), flags) };
        if status != CR_SUCCESS {
            return Err(Error::new(
                ErrorKind::Native,
                format!("Cannot size device list: {status}"),
            ));
        }
        let mut ids = vec![0u16; size as usize];
        let status =
            unsafe { CM_Get_Device_ID_ListW(service.as_ptr(), ids.as_mut_ptr(), size, flags) };
        if status == CR_BUFFER_SMALL {
            continue;
        }
        if status != CR_SUCCESS {
            return Err(Error::new(
                ErrorKind::Native,
                format!("Cannot enumerate devices: {status}"),
            ));
        }
        return Ok(ids);
    }
    Err(Error::new(
        ErrorKind::Native,
        "Device list changed during enumeration",
    ))
}

fn matches_bus(ids: &[u16]) -> bool {
    ids.split(|c| *c == 0)
        .any(|id| String::from_utf16_lossy(id).eq_ignore_ascii_case(VIRTUAL_BUS_ID))
}

// 函数 upper_filters_contains_service：封装对应处理步骤，并集中管理其状态与错误边界。
fn upper_filters_contains_service() -> Result<bool> {
    // 局部变量 key_name：保存名称、路径或文本配置值。
    let key_name = wide(CLASS_KEY);
    // 局部变量 key：保存名称、路径或文本配置值。
    let mut key = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            key_name.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return Ok(false);
    }
    // 局部变量 value_name：保存名称、路径或文本配置值。
    let value_name = wide("UpperFilters");
    // 局部变量 value_type：保存当前处理步骤所需的中间值。
    let mut value_type = 0u32;
    // 局部变量 size：保存长度、数量或容量限制。
    let mut size = 0u32;
    // 局部变量 first：保存当前处理步骤所需的中间值。
    let first = unsafe {
        RegQueryValueExW(
            key,
            value_name.as_ptr(),
            null(),
            &mut value_type,
            null_mut(),
            &mut size,
        )
    };
    if first != ERROR_SUCCESS {
        unsafe { RegCloseKey(key) };
        return Ok(false);
    }
    // 局部变量 bytes：保存当前处理的二进制数据或缓冲区。
    let mut bytes = vec![0u8; size as usize];
    // 局部变量 second：保存当前处理步骤所需的中间值。
    let second = unsafe {
        RegQueryValueExW(
            key,
            value_name.as_ptr(),
            null(),
            &mut value_type,
            bytes.as_mut_ptr(),
            &mut size,
        )
    };
    unsafe { RegCloseKey(key) };
    if second != ERROR_SUCCESS || value_type != REG_MULTI_SZ {
        return Ok(false);
    }
    // 局部变量 words：保存当前处理步骤所需的中间值。
    let words =
        unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<u16>(), bytes.len() / 2) };
    Ok(words
        .split(|value| *value == 0)
        .filter(|part| !part.is_empty())
        .any(|part| String::from_utf16_lossy(part).eq_ignore_ascii_case(SERVICE_NAME)))
}

// 函数 ensure_service_running：等待并确保目标状态已经就绪。
fn ensure_service_running(timeout: Duration) -> Result<bool> {
    // 局部变量 manager：保存对应的系统资源或同步对象句柄。
    let manager = ScHandle::manager()?;
    // 局部变量 name：保存名称、路径或文本配置值。
    let name = wide(SERVICE_NAME);
    // 局部变量 query_raw：保存当前处理步骤所需的中间值。
    let query_raw = unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_STATUS) };
    if query_raw.is_null() {
        return Err(Error::last(ErrorKind::ServiceStartFailed, "OpenServiceW"));
    }
    // 局部变量 query_handle：保存对应的系统资源或同步对象句柄。
    let query_handle = ScHandle(query_raw);
    if query_service(query_handle.0)?.dwCurrentState == SERVICE_RUNNING {
        return Ok(false);
    }
    drop(query_handle);

    // 局部变量 raw：保存当前处理步骤所需的中间值。
    let raw = unsafe {
        OpenServiceW(
            manager.0,
            name.as_ptr(),
            SERVICE_QUERY_STATUS | SERVICE_START,
        )
    };
    if raw.is_null() {
        return Err(Error::last(ErrorKind::ServiceStartFailed, "OpenServiceW"));
    }
    // 局部变量 service：保存对应的系统资源或同步对象句柄。
    let service = ScHandle(raw);
    // 局部变量 status：保存操作返回的状态码或结果。
    let mut status = query_service(service.0)?;
    if status.dwCurrentState == SERVICE_RUNNING {
        return Ok(false);
    }
    if status.dwCurrentState == SERVICE_STOPPED
        && unsafe { StartServiceW(service.0, 0, null()) } == 0
    {
        // 局部变量 error：保存操作返回的状态码或结果。
        let error = unsafe { GetLastError() };
        if error != ERROR_SERVICE_ALREADY_RUNNING {
            return Err(Error::win32(
                ErrorKind::ServiceStartFailed,
                "StartServiceW",
                error,
            ));
        }
    }
    // 局部变量 begin：保存当前处理步骤所需的中间值。
    let begin = Instant::now();
    while begin.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(100));
        status = query_service(service.0)?;
        if status.dwCurrentState == SERVICE_RUNNING {
            return Ok(true);
        }
        if status.dwCurrentState == SERVICE_STOPPED && status.dwWin32ExitCode != 0 {
            return Err(Error::win32(
                ErrorKind::ServiceStartFailed,
                "driver stopped during startup",
                status.dwWin32ExitCode,
            ));
        }
    }
    Err(Error::new(
        ErrorKind::ServiceStartFailed,
        "timed out waiting for com-monitor to start",
    ))
}

// 函数 query_service：查询并返回对应状态或标识值。
fn query_service(service: SC_HANDLE) -> Result<SERVICE_STATUS_PROCESS> {
    // 局部变量 status：保存操作返回的状态码或结果。
    let mut status: SERVICE_STATUS_PROCESS = unsafe { zeroed() };
    // 局部变量 needed：保存当前处理步骤所需的中间值。
    let mut needed = 0u32;
    // 局部变量 success：保存当前处理步骤所需的中间值。
    let success = unsafe {
        QueryServiceStatusEx(
            service,
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
            size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut needed,
        )
    };
    if success == 0 {
        Err(Error::last(
            ErrorKind::ServiceStartFailed,
            "QueryServiceStatusEx",
        ))
    } else {
        Ok(status)
    }
}

// 函数 install_elevated：封装对应处理步骤，并集中管理其状态与错误边界。
fn install_elevated(force_reinstall: bool) -> Result<u32> {
    // 局部变量 directory：保存当前处理步骤所需的中间值。
    let directory = extract_assets()?;
    // 局部变量 script：保存当前处理步骤所需的中间值。
    let script = directory.join("install.ps1");
    // 局部变量 parameters：保存当前处理步骤所需的中间值。
    let parameters = format!(
        "-NoLogo -NoProfile -ExecutionPolicy Bypass -File \"{}\" -PackageDirectory \"{}\" -WaitOnError{}",
        script.display(),
        directory.display(),
        if force_reinstall {
            " -ForceReinstall"
        } else {
            ""
        },
    );
    // 局部变量 file：保存当前处理步骤所需的中间值。
    let file = wide("powershell.exe");
    // 局部变量 verb：保存当前处理步骤所需的中间值。
    let verb = wide("runas");
    // 局部变量 parameters：保存当前处理步骤所需的中间值。
    let parameters = wide(&parameters);
    // 局部变量 execute：保存当前处理步骤所需的中间值。
    let mut execute: SHELLEXECUTEINFOW = unsafe { zeroed() };
    execute.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    execute.fMask = SEE_MASK_NOCLOSEPROCESS;
    execute.lpVerb = verb.as_ptr();
    execute.lpFile = file.as_ptr();
    execute.lpParameters = parameters.as_ptr();
    execute.nShow = SW_SHOWNORMAL;
    if unsafe { ShellExecuteExW(&mut execute) } == 0 {
        // 局部变量 error：保存操作返回的状态码或结果。
        let error = unsafe { GetLastError() };
        // 局部变量 _：保存当前处理步骤所需的中间值。
        let _ = fs::remove_dir_all(&directory);
        return Err(Error::win32(
            if error == ERROR_CANCELLED {
                ErrorKind::ElevationCancelled
            } else {
                ErrorKind::InstallFailed
            },
            "ShellExecuteExW",
            error,
        ));
    }
    unsafe { WaitForSingleObject(execute.hProcess, INFINITE) };
    // 局部变量 exit_code：保存操作返回的状态码或结果。
    let mut exit_code = 0u32;
    // 局部变量 got_code：保存操作返回的状态码或结果。
    let got_code = unsafe { GetExitCodeProcess(execute.hProcess, &mut exit_code) };
    unsafe { CloseHandle(execute.hProcess) };
    // 局部变量 _：保存当前处理步骤所需的中间值。
    let _ = fs::remove_dir_all(&directory);
    if got_code == 0 {
        return Err(Error::last(ErrorKind::InstallFailed, "GetExitCodeProcess"));
    }
    Ok(exit_code)
}

// 函数 extract_assets：封装对应处理步骤，并集中管理其状态与错误边界。
fn extract_assets() -> Result<PathBuf> {
    // 局部变量 suffix：保存当前处理步骤所需的中间值。
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    // 局部变量 directory：保存当前处理步骤所需的中间值。
    let directory = std::env::temp_dir()
        .join("laolaolulu.serialport")
        .join(format!("{}-{suffix:x}", std::process::id()));
    fs::create_dir_all(&directory)
        .map_err(|error| Error::io(ErrorKind::InstallFailed, "create asset directory", error))?;
    for (name, bytes) in [
        (
            "install.ps1",
            include_bytes!("../assets/install.ps1").as_slice(),
        ),
        (
            "uninstall.ps1",
            include_bytes!("../assets/uninstall.ps1").as_slice(),
        ),
        (
            "restart-ports.ps1",
            include_bytes!("../assets/restart-ports.ps1").as_slice(),
        ),
        (
            "WDRLocalTestCert.cer",
            include_bytes!("../assets/WDRLocalTestCert.cer").as_slice(),
        ),
        (
            "com_tool.inf",
            include_bytes!("../assets/com_tool.inf").as_slice(),
        ),
        (
            "com_tool.sys",
            include_bytes!("../assets/com_tool.sys").as_slice(),
        ),
        (
            "com_tool.cat",
            include_bytes!("../assets/com_tool.cat").as_slice(),
        ),
        (
            "com_virtual.inf",
            include_bytes!("../assets/com_virtual.inf").as_slice(),
        ),
        (
            "com_virtual.sys",
            include_bytes!("../assets/com_virtual.sys").as_slice(),
        ),
        (
            "com_virtual.cat",
            include_bytes!("../assets/com_virtual.cat").as_slice(),
        ),
    ] {
        // 局部变量 target：保存当前处理步骤所需的中间值。
        let target = directory.join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                Error::io(ErrorKind::InstallFailed, "create asset subdirectory", error)
            })?;
        }
        fs::write(target, bytes)
            .map_err(|error| Error::io(ErrorKind::InstallFailed, "extract driver asset", error))?;
    }
    Ok(directory)
}

// 结构体 ScHandle：集中表达该模块中的相关数据和行为。
struct ScHandle(SC_HANDLE);

impl ScHandle {
    // 函数 manager：封装对应处理步骤，并集中管理其状态与错误边界。
    fn manager() -> Result<Self> {
        // 局部变量 handle：保存对应的系统资源或同步对象句柄。
        let handle = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
        if handle.is_null() {
            Err(Error::last(ErrorKind::Native, "OpenSCManagerW"))
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for ScHandle {
    // 函数 drop：释放持有的句柄、内存或同步资源。
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

// 结构体 NamedMutex：集中表达该模块中的相关数据和行为。
struct NamedMutex(HANDLE);

impl NamedMutex {
    // 函数 acquire：获取资源所有权并防止并发冲突。
    fn acquire(name: &str, timeout: Duration) -> Result<Self> {
        // 局部变量 name：保存名称、路径或文本配置值。
        let name = wide(name);
        // 局部变量 handle：保存对应的系统资源或同步对象句柄。
        let handle = unsafe { CreateMutexW(null(), FALSE, name.as_ptr()) };
        if handle.is_null() {
            return Err(Error::last(ErrorKind::Native, "CreateMutexW"));
        }
        // 局部变量 millis：保存当前处理步骤所需的中间值。
        let millis = timeout.as_millis().min(u32::MAX as u128) as u32;
        match unsafe { WaitForSingleObject(handle, millis) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            WAIT_TIMEOUT => {
                unsafe { CloseHandle(handle) };
                Err(Error::new(
                    ErrorKind::Timeout,
                    "timed out waiting for SDK initialization lock",
                ))
            }
            _ => {
                // 局部变量 error：保存操作返回的状态码或结果。
                let error = Error::last(ErrorKind::Native, "WaitForSingleObject");
                unsafe { CloseHandle(handle) };
                Err(error)
            }
        }
    }
}

impl Drop for NamedMutex {
    // 函数 drop：释放持有的句柄、内存或同步资源。
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

// 函数 wide：封装对应处理步骤，并集中管理其状态与错误边界。
fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}

// 函数 read_utf16：读取并解析输入数据，返回校验后的结果。
fn read_utf16(bytes: &[u8]) -> Result<String> {
    if !bytes.len().is_multiple_of(2) {
        return Err(Error::new(ErrorKind::Protocol, "unaligned UTF-16 field"));
    }
    // 局部变量 words：保存当前处理步骤所需的中间值。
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
    fn recognizes_bus_hardware_ids() {
        assert!(matches_bus(&wide("other\0root\\comvirtual_bus\0")));
        assert!(!matches_bus(&wide(r"ROOT\COMVIRTUAL_BUS_OTHER")));
        assert!(!matches_bus(&[]));
    }

    #[test]
    #[ignore = "requires an installed virtual bus"]
    fn detects_installed_bus() {
        assert!(virtual_bus_present().unwrap());
        assert!(upper_filters_contains_service().unwrap());
    }

    #[test]
    // 函数 normalizes_valid_ports：封装对应处理步骤，并集中管理其状态与错误边界。
    fn normalizes_valid_ports() {
        assert_eq!(normalize_port("com3").unwrap(), "COM3");
        assert_eq!(normalize_port("COM256").unwrap(), "COM256");
    }

    #[test]
    // 函数 rejects_noncanonical_ports：封装对应处理步骤，并集中管理其状态与错误边界。
    fn rejects_noncanonical_ports() {
        for value in ["COM0", "COM257", "COM03", "COM", "LPT1"] {
            assert!(normalize_port(value).is_err(), "{value}");
        }
    }
}
