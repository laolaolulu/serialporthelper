// Copyright (c) 2026 laolaolulu.
// License: MIT OR Apache-2.0

//! KMDF Ports-class upper filter with a Win32 control interface.

#![no_std]

mod abi;
mod control;
mod device;
mod io;
mod ring;
mod wdf_compat;
mod wdf_context;

use core::sync::atomic::AtomicU16;

use wdk::{nt_success, println};
use wdk_sys::{
    NTSTATUS, PCUNICODE_STRING, REG_DWORD, RTL_REGISTRY_ABSOLUTE, STATUS_SUCCESS, WDFDRIVER,
    WDFOBJECT, WDFREQUEST, call_unsafe_wdf_function_binding,
};

macro_rules! wdf_size_const {
    ($name:ident, $ty:ty) => {
        const $name: wdk_sys::ULONG = {
            const SIZE: usize = core::mem::size_of::<$ty>();
            const { assert!(SIZE <= wdk_sys::ULONG::MAX as usize) };
            SIZE as wdk_sys::ULONG
        };
    };
}

pub(crate) use wdf_size_const;

pub struct FilterDeviceContext {
    pub port_index: AtomicU16,
}
crate::wdf_context::declare_context_type!(FilterDeviceContext);

pub struct RequestContext {
    pub process_id: u32,
}
crate::wdf_context::declare_context_type!(RequestContext);

pub struct ClientContext {
    pub cursor: u64,
}
crate::wdf_context::declare_context_type_with_name!(ClientContext, get_client_context);

/// Initializes the monitor subsystem after the containing driver created its
/// WDFDRIVER.
///
/// # Safety
///
/// `driver_handle` and `registry_path` must belong to the live containing
/// driver, and this function must be called exactly once before PnP callbacks.
pub unsafe fn initialize(driver_handle: WDFDRIVER, registry_path: PCUNICODE_STRING) -> NTSTATUS {
    // SAFETY: DriverEntry is single-threaded and precedes device callbacks.
    let status = unsafe { ring::EVENT_RING.initialize() };
    if !nt_success(status) {
        println!("[com-monitor] event ring initialization failed: {status:#010X}");
        record_init_status(registry_path, 20, status);
        return status;
    }

    // SAFETY: The driver and event ring are fully initialized.
    let status = unsafe { control::create(driver_handle, registry_path) };
    if !nt_success(status) {
        println!("[com-monitor] control device creation failed: {status:#010X}");
        record_init_status(registry_path, 30, status);
        return status;
    }

    record_init_status(registry_path, 100, STATUS_SUCCESS);
    println!("[com-monitor] loaded; monitoring list is empty");
    STATUS_SUCCESS
}

pub extern "C" fn evt_driver_cleanup(_object: WDFOBJECT) {
    // Do not clear the globally cached WDF handles here. A parent driver's
    // cleanup callback can run before cleanup callbacks for its child filter
    // devices; those callbacks still update EVENT_RING and require its lock.
    // WDF owns and destroys the memory and spin lock after callbacks drain,
    // and the module's static state disappears when the driver unloads.
}

pub extern "C" fn evt_driver_device_add(
    driver: WDFDRIVER,
    device_init: *mut wdk_sys::WDFDEVICE_INIT,
) -> NTSTATUS {
    device::evt_driver_device_add(driver, device_init)
}

pub(crate) fn complete_request(request: WDFREQUEST, status: NTSTATUS, information: usize) {
    // SAFETY: Callers own an uncompleted request.
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestCompleteWithInformation,
            request,
            status,
            information as u64,
        );
    }
}

pub(crate) fn record_init_status(registry_path: PCUNICODE_STRING, stage: u32, status: NTSTATUS) {
    let Some(registry_path) = (unsafe { registry_path.as_ref() }) else {
        return;
    };
    let mut path = [0u16; 512];
    let chars = core::cmp::min(registry_path.Length as usize / 2, path.len() - 1);
    if chars == 0 || registry_path.Buffer.is_null() {
        return;
    }
    // SAFETY: DriverEntry supplies a valid counted registry path.
    unsafe {
        core::ptr::copy_nonoverlapping(registry_path.Buffer, path.as_mut_ptr(), chars);
    }

    let stage_name = wide_null("ComMonitorInitStage");
    let status_name = wide_null("ComMonitorInitStatus");
    let status_value = status as u32;
    // SAFETY: All strings are null-terminated, and value pointers are valid
    // for the duration of each synchronous registry call.
    unsafe {
        let _ = wdk_sys::ntddk::RtlWriteRegistryValue(
            RTL_REGISTRY_ABSOLUTE,
            path.as_ptr(),
            stage_name.as_ptr(),
            REG_DWORD,
            (&raw const stage).cast_mut().cast(),
            core::mem::size_of::<u32>() as u32,
        );
        let _ = wdk_sys::ntddk::RtlWriteRegistryValue(
            RTL_REGISTRY_ABSOLUTE,
            path.as_ptr(),
            status_name.as_ptr(),
            REG_DWORD,
            (&raw const status_value).cast_mut().cast(),
            core::mem::size_of::<u32>() as u32,
        );
    }
}

fn wide_null(value: &str) -> [u16; 64] {
    let mut output = [0u16; 64];
    for (index, ch) in value.encode_utf16().take(output.len() - 1).enumerate() {
        output[index] = ch;
    }
    output
}
