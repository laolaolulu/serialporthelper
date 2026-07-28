#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("serialport-helper supports Windows x64 targets only");

mod error;
mod event;
mod native;
mod virtual_port;

pub use error::{Error, ErrorKind, Result};
pub use event::{Direction, Event, EventFlags};
pub use virtual_port::{
    FrameChannel, MessageChannel, VirtualDriverVersion, VirtualFrame, VirtualFrameFlags,
    VirtualMessage, VirtualPortInfo, VirtualPortState, VirtualPorts,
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

const SERVICE_NAME: &str = "com-monitor";
const DEVICE_PATH: &str = r"\\.\com-monitor";
const CLASS_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}";
const VIRTUAL_BUS_SERVICE: &str = "com-virtual";
const VIRTUAL_ROOT_KEY: &str = r"SYSTEM\CurrentControlSet\Enum\ROOT\COMVIRTUAL_BUS";

#[derive(Debug, Clone)]
pub struct Options {
    pub initialization_timeout: Duration,
    pub service_start_timeout: Duration,
    pub monitor_read_buffer_size: usize,
    pub virtual_read_buffer_size: usize,
    pub auto_install: bool,
    pub force_reinstall: bool,
}

impl Default for Options {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriverVersion {
    pub abi_version: u16,
    pub event_header_size: u16,
    pub max_payload: u32,
    pub max_monitored_ports: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortStatus {
    pub name: String,
    pub present: bool,
    pub monitoring: bool,
}

pub struct Session {
    monitor: Monitor,
    virtual_ports: VirtualPorts,
    installation_changed: bool,
    restart_required: bool,
}

impl Session {
    pub fn initialize(options: Options) -> Result<Self> {
        let _guard = NamedMutex::acquire(
            r"Global\SerialPort.Helper.Initialize",
            options.initialization_timeout,
        )?;
        let mut installation_changed = false;
        let mut restart_required = false;
        if !installation_complete()? || options.force_reinstall {
            if !options.auto_install {
                return Err(Error::new(
                    ErrorKind::NotInstalled,
                    "the complete SerialPort.Helper driver suite is not installed",
                ));
            }
            if !test_signing_enabled()? {
                return Err(Error::new(
                    ErrorKind::TestSigningRequired,
                    "Windows is not booted in Test Signing mode",
                ));
            }
            let exit_code = install_elevated(options.force_reinstall)?;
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
        let monitor = Monitor::open(options.monitor_read_buffer_size)?;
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

    pub fn monitor(&self) -> &Monitor {
        &self.monitor
    }

    pub fn virtual_ports(&self) -> &VirtualPorts {
        &self.virtual_ports
    }

    pub fn installation_changed(&self) -> bool {
        self.installation_changed
    }

    pub fn restart_required(&self) -> bool {
        self.restart_required
    }
}

pub struct Monitor {
    handle: HANDLE,
    read_buffer_size: usize,
    pending: Mutex<VecDeque<Event>>,
    version: DriverVersion,
}

unsafe impl Send for Monitor {}
unsafe impl Sync for Monitor {}

impl Monitor {
    fn open(read_buffer_size: usize) -> Result<Self> {
        if read_buffer_size < EVENT_HEADER_SIZE {
            return Err(Error::new(
                ErrorKind::Protocol,
                "monitor_read_buffer_size must be at least 120 bytes",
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

        let version = match query_version(handle) {
            Ok(value) => value,
            Err(error) => {
                unsafe { CloseHandle(handle) };
                return Err(error);
            }
        };
        if version.abi_version != ABI_VERSION
            || version.event_header_size as usize != EVENT_HEADER_SIZE
        {
            unsafe { CloseHandle(handle) };
            return Err(Error::new(
                ErrorKind::AbiMismatch,
                format!(
                    "driver ABI {}/{} is incompatible",
                    version.abi_version, version.event_header_size
                ),
            ));
        }
        Ok(Self {
            handle,
            read_buffer_size,
            pending: Mutex::new(VecDeque::new()),
            version,
        })
    }

    pub fn version(&self) -> DriverVersion {
        self.version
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

fn query_version(handle: HANDLE) -> Result<DriverVersion> {
    let mut output = [0u8; 12];
    ioctl(handle, IOCTL_GET_VERSION, None, Some(&mut output))?;
    Ok(DriverVersion {
        abi_version: u16::from_le_bytes(output[0..2].try_into().unwrap()),
        event_header_size: u16::from_le_bytes(output[2..4].try_into().unwrap()),
        max_payload: u32::from_le_bytes(output[4..8].try_into().unwrap()),
        max_monitored_ports: u32::from_le_bytes(output[8..12].try_into().unwrap()),
    })
}

fn ioctl(handle: HANDLE, code: u32, input: Option<&[u8]>, output: Option<&mut [u8]>) -> Result<()> {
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
        } else if unsafe { GetOverlappedResult(handle, &mut overlapped, &mut returned, TRUE) } == 0
        {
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

fn read_overlapped(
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
                GetOverlappedResult(handle, &mut overlapped, &mut transferred, TRUE);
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
    let success = unsafe { GetOverlappedResult(handle, &mut overlapped, &mut transferred, FALSE) };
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

fn installation_complete() -> Result<bool> {
    Ok(service_exists(SERVICE_NAME)?
        && service_exists(VIRTUAL_BUS_SERVICE)?
        && upper_filters_contains_service()?
        && registry_key_exists(VIRTUAL_ROOT_KEY))
}

fn service_exists(service_name: &str) -> Result<bool> {
    let manager = ScHandle::manager()?;
    let name = wide(service_name);
    let service = unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_STATUS) };
    if service.is_null() {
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

fn registry_key_exists(path: &str) -> bool {
    let path = wide(path);
    let mut key = null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            path.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if status == ERROR_SUCCESS {
        unsafe { RegCloseKey(key) };
        true
    } else {
        false
    }
}

fn upper_filters_contains_service() -> Result<bool> {
    let key_name = wide(CLASS_KEY);
    let mut key = null_mut();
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
    let value_name = wide("UpperFilters");
    let mut value_type = 0u32;
    let mut size = 0u32;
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
    let mut bytes = vec![0u8; size as usize];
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
    let words =
        unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<u16>(), bytes.len() / 2) };
    Ok(words
        .split(|value| *value == 0)
        .filter(|part| !part.is_empty())
        .any(|part| String::from_utf16_lossy(part).eq_ignore_ascii_case(SERVICE_NAME)))
}

fn ensure_service_running(timeout: Duration) -> Result<bool> {
    let manager = ScHandle::manager()?;
    let name = wide(SERVICE_NAME);
    let query_raw = unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_STATUS) };
    if query_raw.is_null() {
        return Err(Error::last(ErrorKind::ServiceStartFailed, "OpenServiceW"));
    }
    let query_handle = ScHandle(query_raw);
    if query_service(query_handle.0)?.dwCurrentState == SERVICE_RUNNING {
        return Ok(false);
    }
    drop(query_handle);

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
    let service = ScHandle(raw);
    let mut status = query_service(service.0)?;
    if status.dwCurrentState == SERVICE_RUNNING {
        return Ok(false);
    }
    if status.dwCurrentState == SERVICE_STOPPED
        && unsafe { StartServiceW(service.0, 0, null()) } == 0
    {
        let error = unsafe { GetLastError() };
        if error != ERROR_SERVICE_ALREADY_RUNNING {
            return Err(Error::win32(
                ErrorKind::ServiceStartFailed,
                "StartServiceW",
                error,
            ));
        }
    }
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

fn query_service(service: SC_HANDLE) -> Result<SERVICE_STATUS_PROCESS> {
    let mut status: SERVICE_STATUS_PROCESS = unsafe { zeroed() };
    let mut needed = 0u32;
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

fn test_signing_enabled() -> Result<bool> {
    #[repr(C)]
    struct CodeIntegrity {
        length: u32,
        options: u32,
    }
    unsafe extern "system" {
        fn NtQuerySystemInformation(
            class: i32,
            information: *mut c_void,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }
    let mut information = CodeIntegrity {
        length: size_of::<CodeIntegrity>() as u32,
        options: 0,
    };
    let status = unsafe {
        NtQuerySystemInformation(
            103,
            (&mut information as *mut CodeIntegrity).cast(),
            information.length,
            null_mut(),
        )
    };
    if status != 0 {
        return Err(Error::new(
            ErrorKind::Native,
            format!("NtQuerySystemInformation failed: 0x{status:08X}"),
        ));
    }
    Ok(information.options & 0x2 != 0)
}

fn install_elevated(force_reinstall: bool) -> Result<u32> {
    let directory = extract_assets()?;
    let script = directory.join("install.ps1");
    let parameters = format!(
        "-NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\" -PackageDirectory \"{}\" -NonInteractive{}",
        script.display(),
        directory.display(),
        if force_reinstall {
            " -ForceReinstall"
        } else {
            ""
        },
    );
    let file = wide("powershell.exe");
    let verb = wide("runas");
    let parameters = wide(&parameters);
    let mut execute: SHELLEXECUTEINFOW = unsafe { zeroed() };
    execute.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    execute.fMask = SEE_MASK_NOCLOSEPROCESS;
    execute.lpVerb = verb.as_ptr();
    execute.lpFile = file.as_ptr();
    execute.lpParameters = parameters.as_ptr();
    execute.nShow = SW_SHOWNORMAL as i32;
    if unsafe { ShellExecuteExW(&mut execute) } == 0 {
        let error = unsafe { GetLastError() };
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
    let mut exit_code = 0u32;
    let got_code = unsafe { GetExitCodeProcess(execute.hProcess, &mut exit_code) };
    unsafe { CloseHandle(execute.hProcess) };
    let _ = fs::remove_dir_all(&directory);
    if got_code == 0 {
        return Err(Error::last(ErrorKind::InstallFailed, "GetExitCodeProcess"));
    }
    Ok(exit_code)
}

fn extract_assets() -> Result<PathBuf> {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let directory = std::env::temp_dir()
        .join("SerialPort.Helper")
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
            "driver-test.cer",
            include_bytes!("../assets/driver-test.cer").as_slice(),
        ),
        (
            "drivers/monitor/com_monitor.inf",
            include_bytes!("../assets/drivers/monitor/com_monitor.inf").as_slice(),
        ),
        (
            "drivers/monitor/com_monitor.sys",
            include_bytes!("../assets/drivers/monitor/com_monitor.sys").as_slice(),
        ),
        (
            "drivers/monitor/com_monitor.cat",
            include_bytes!("../assets/drivers/monitor/com_monitor.cat").as_slice(),
        ),
        (
            "drivers/virtual/com_virtual_bus.inf",
            include_bytes!("../assets/drivers/virtual/com_virtual_bus.inf").as_slice(),
        ),
        (
            "drivers/virtual/com_virtual.sys",
            include_bytes!("../assets/drivers/virtual/com_virtual.sys").as_slice(),
        ),
        (
            "drivers/virtual/com_virtual_bus.cat",
            include_bytes!("../assets/drivers/virtual/com_virtual_bus.cat").as_slice(),
        ),
        (
            "drivers/virtual/com_virtual_port.inf",
            include_bytes!("../assets/drivers/virtual/com_virtual_port.inf").as_slice(),
        ),
        (
            "drivers/virtual/com_virtual_port.sys",
            include_bytes!("../assets/drivers/virtual/com_virtual_port.sys").as_slice(),
        ),
        (
            "drivers/virtual/com_virtual_port.cat",
            include_bytes!("../assets/drivers/virtual/com_virtual_port.cat").as_slice(),
        ),
    ] {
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

struct ScHandle(SC_HANDLE);

impl ScHandle {
    fn manager() -> Result<Self> {
        let handle = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
        if handle.is_null() {
            Err(Error::last(ErrorKind::Native, "OpenSCManagerW"))
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for ScHandle {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

struct NamedMutex(HANDLE);

impl NamedMutex {
    fn acquire(name: &str, timeout: Duration) -> Result<Self> {
        let name = wide(name);
        let handle = unsafe { CreateMutexW(null(), FALSE, name.as_ptr()) };
        if handle.is_null() {
            return Err(Error::last(ErrorKind::Native, "CreateMutexW"));
        }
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
                let error = Error::last(ErrorKind::Native, "WaitForSingleObject");
                unsafe { CloseHandle(handle) };
                Err(error)
            }
        }
    }
}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}

fn read_utf16(bytes: &[u8]) -> Result<String> {
    if bytes.len() % 2 != 0 {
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
