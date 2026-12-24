//! 管理 Windows COM Name Arbiter (msports.dll) 中的端口占用记录。

use crate::{
    error::{Error, ErrorKind, Result},
    wide,
};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::*, Registry::*},
};

const CLAIMS_KEY: &str = r"SOFTWARE\laolaolulu.serialport\ComDbClaims";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClaimResult {
    AlreadyClaimed,
    PreviouslyOwned,
    NewlyClaimed,
}

type ComDbOpenFn = unsafe extern "system" fn(*mut *mut c_void) -> i32;
type ComDbCloseFn = unsafe extern "system" fn(*mut c_void) -> i32;
type ComDbClaimPortFn = unsafe extern "system" fn(*mut c_void, u32, i32, *mut i32) -> i32;
type ComDbReleasePortFn = unsafe extern "system" fn(*mut c_void, u32) -> i32;

struct Msports {
    module: HMODULE,
    open: ComDbOpenFn,
    close: ComDbCloseFn,
    claim_port: ComDbClaimPortFn,
    release_port: ComDbReleasePortFn,
}

impl Msports {
    fn load() -> Result<Self> {
        let name = wide("msports.dll");
        let module = unsafe { LoadLibraryW(name.as_ptr()) };
        if module.is_null() {
            return Err(Error::last(ErrorKind::Native, "LoadLibraryW(msports.dll)"));
        }
        unsafe {
            let Some(open) = load_fn::<ComDbOpenFn>(module, b"ComDBOpen\0") else {
                FreeLibrary(module);
                return Err(Error::last(ErrorKind::Native, "GetProcAddress(ComDBOpen)"));
            };
            let Some(close) = load_fn::<ComDbCloseFn>(module, b"ComDBClose\0") else {
                FreeLibrary(module);
                return Err(Error::last(ErrorKind::Native, "GetProcAddress(ComDBClose)"));
            };
            let Some(claim_port) = load_fn::<ComDbClaimPortFn>(module, b"ComDBClaimPort\0") else {
                FreeLibrary(module);
                return Err(Error::last(
                    ErrorKind::Native,
                    "GetProcAddress(ComDBClaimPort)",
                ));
            };
            let Some(release_port) = load_fn::<ComDbReleasePortFn>(module, b"ComDBReleasePort\0")
            else {
                FreeLibrary(module);
                return Err(Error::last(
                    ErrorKind::Native,
                    "GetProcAddress(ComDBReleasePort)",
                ));
            };
            Ok(Self {
                module,
                open,
                close,
                claim_port,
                release_port,
            })
        }
    }
}

impl Drop for Msports {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.module) };
    }
}

unsafe fn load_fn<T: Copy>(module: HMODULE, symbol: &[u8]) -> Option<T> {
    let proc = unsafe { GetProcAddress(module, symbol.as_ptr() as *const u8) }?;
    Some(unsafe { std::mem::transmute_copy(&proc) })
}

pub(crate) fn claim(port: u16) -> Result<ClaimResult> {
    if is_owned(port) {
        return Ok(ClaimResult::PreviouslyOwned);
    }
    let msports = Msports::load()?;
    let mut db: *mut c_void = null_mut();
    let status = unsafe { (msports.open)(&mut db) };
    if status != ERROR_SUCCESS as i32 {
        return Err(Error::win32(ErrorKind::Native, "ComDBOpen", status as u32));
    }
    let mut forced = 0i32;
    let status = unsafe { (msports.claim_port)(db, port as u32, 0, &mut forced) };
    unsafe { (msports.close)(db) };
    if status == ERROR_SHARING_VIOLATION as i32 {
        return Ok(ClaimResult::AlreadyClaimed);
    }
    if status != ERROR_SUCCESS as i32 {
        return Err(Error::win32(
            ErrorKind::Native,
            "ComDBClaimPort",
            status as u32,
        ));
    }
    Ok(ClaimResult::NewlyClaimed)
}

pub(crate) fn mark_owned(port: u16) -> Result<()> {
    let key_path = wide(CLAIMS_KEY);
    let mut key = null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            key_path.as_ptr(),
            0,
            null(),
            0,
            KEY_SET_VALUE,
            null(),
            &mut key,
            null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(Error::win32(ErrorKind::Native, "RegCreateKeyExW", status));
    }
    let value_name = wide(format!("COM{port}"));
    let flag: u32 = 1;
    let status = unsafe {
        RegSetValueExW(
            key,
            value_name.as_ptr(),
            0,
            REG_DWORD,
            (&flag as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    unsafe { RegCloseKey(key) };
    if status != ERROR_SUCCESS {
        return Err(Error::win32(ErrorKind::Native, "RegSetValueExW", status));
    }
    Ok(())
}

pub(crate) fn rollback_new_claim(port: u16) {
    let _ = release(port);
    remove_owned_marker(port);
}

pub(crate) fn release_if_owned(port: u16) -> Result<()> {
    if !is_owned(port) {
        return Ok(());
    }
    release(port)?;
    remove_owned_marker(port);
    Ok(())
}

pub(crate) fn release_all_owned() -> Result<()> {
    let key_path = wide(CLAIMS_KEY);
    let mut key = null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            key_path.as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return Ok(());
    }
    let mut ports = Vec::new();
    let mut index = 0u32;
    loop {
        let mut name_buf = [0u16; 64];
        let mut name_len = name_buf.len() as u32;
        let mut value_type = 0u32;
        let mut data = 0u32;
        let mut data_len = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegEnumValueW(
                key,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                null_mut(),
                &mut value_type,
                (&mut data as *mut u32).cast(),
                &mut data_len,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status != ERROR_SUCCESS {
            break;
        }
        index += 1;
        if value_type == REG_DWORD && data != 0 {
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if let Some(num_str) = name.to_ascii_uppercase().strip_prefix("COM") {
                if let Ok(port) = num_str.parse::<u16>() {
                    if (1..=256).contains(&port) {
                        ports.push((name, port));
                    }
                }
            }
        }
    }
    for (name, port) in ports {
        release(port)?;
        let value_name = wide(&name);
        unsafe { RegDeleteValueW(key, value_name.as_ptr()) };
    }
    unsafe { RegCloseKey(key) };
    Ok(())
}

fn is_owned(port: u16) -> bool {
    let key_path = wide(CLAIMS_KEY);
    let value_name = wide(format!("COM{port}"));
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key_path.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    status == ERROR_SUCCESS && data != 0
}

fn release(port: u16) -> Result<()> {
    let msports = Msports::load()?;
    let mut db: *mut c_void = null_mut();
    let status = unsafe { (msports.open)(&mut db) };
    if status != ERROR_SUCCESS as i32 {
        return Err(Error::win32(ErrorKind::Native, "ComDBOpen", status as u32));
    }
    let status = unsafe { (msports.release_port)(db, port as u32) };
    unsafe { (msports.close)(db) };
    if status != ERROR_SUCCESS as i32 {
        return Err(Error::win32(
            ErrorKind::Native,
            "ComDBReleasePort",
            status as u32,
        ));
    }
    Ok(())
}

fn remove_owned_marker(port: u16) {
    let key_path = wide(CLAIMS_KEY);
    let mut key = null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            key_path.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if status == ERROR_SUCCESS {
        let value_name = wide(format!("COM{port}"));
        unsafe {
            RegDeleteValueW(key, value_name.as_ptr());
            RegCloseKey(key);
        }
    }
}
