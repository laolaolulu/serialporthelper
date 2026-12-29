//! 驱动安装状态检查、嵌入资源释放、提权安装与服务启动。

use crate::{
    error::{Error, ErrorKind, Result},
    wide,
};
use std::{
    fs,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::*,
    Foundation::*,
    System::{Registry::*, Services::*, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
};

const SERVICE_NAME: &str = "com-tool";
const CLASS_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}";
const VIRTUAL_BUS_ID: &str = r"ROOT\COMVIRTUAL_BUS";

pub(crate) fn installation_complete() -> Result<bool> {
    Ok(service_exists(SERVICE_NAME)?
        && upper_filters_contains_service()?
        && virtual_bus_present()?)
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

pub(crate) fn ensure_service_running(timeout: Duration) -> Result<bool> {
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
        "timed out waiting for com-tool to start",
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

pub(crate) fn install_elevated(force_reinstall: bool) -> Result<u32> {
    let directory = extract_assets()?;
    let script = directory.join("install.ps1");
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
    let result = run_elevated(&parameters, SW_SHOWNORMAL, ErrorKind::InstallFailed);
    let _ = fs::remove_dir_all(&directory);
    result
}

/// Run only the system PowerShell executable and wait for the helper result.
pub(crate) fn run_elevated(parameters: &str, show: i32, error_kind: ErrorKind) -> Result<u32> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut system = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    if len == 0 || len >= system.len() {
        return Err(Error::last(error_kind, "GetSystemDirectoryW"));
    }
    let mut file = system[..len].to_vec();
    file.extend(wide(r"\WindowsPowerShell\v1.0\powershell.exe"));
    let verb = wide("runas");
    let parameters = wide(parameters);
    let mut execute: SHELLEXECUTEINFOW = unsafe { zeroed() };
    execute.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    execute.fMask = SEE_MASK_NOCLOSEPROCESS;
    execute.lpVerb = verb.as_ptr();
    execute.lpFile = file.as_ptr();
    execute.lpParameters = parameters.as_ptr();
    execute.nShow = show;
    if unsafe { ShellExecuteExW(&mut execute) } == 0 {
        let error = unsafe { GetLastError() };
        return Err(Error::win32(
            if error == ERROR_CANCELLED {
                ErrorKind::ElevationCancelled
            } else {
                error_kind
            },
            "ShellExecuteExW",
            error,
        ));
    }
    unsafe { WaitForSingleObject(execute.hProcess, INFINITE) };
    let mut exit_code = 0u32;
    let got_code = unsafe { GetExitCodeProcess(execute.hProcess, &mut exit_code) };
    unsafe { CloseHandle(execute.hProcess) };
    if got_code == 0 {
        return Err(Error::last(error_kind, "GetExitCodeProcess"));
    }
    Ok(exit_code)
}

fn extract_assets() -> Result<PathBuf> {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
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

pub(crate) struct NamedMutex(HANDLE);

impl NamedMutex {
    pub(crate) fn acquire(name: &str, timeout: Duration) -> Result<Self> {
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
}
