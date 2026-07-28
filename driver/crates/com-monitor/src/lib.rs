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

#[cfg(not(test))]
extern crate wdk_panic;

use core::sync::atomic::AtomicU16;

use wdk::{nt_success, println};
use wdk_sys::{
    DRIVER_OBJECT, NTSTATUS, PCUNICODE_STRING, PDRIVER_OBJECT, REG_DWORD, RTL_REGISTRY_ABSOLUTE,
    STATUS_SUCCESS, WDF_DRIVER_CONFIG, WDFDRIVER, WDFOBJECT, WDFREQUEST,
    call_unsafe_wdf_function_binding,
};

use crate::wdf_compat::ObjectAttributes;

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

wdf_size_const!(WDF_DRIVER_CONFIG_SIZE, WDF_DRIVER_CONFIG);

/// Windows/KMDF driver entry point.
///
/// # Safety
///
/// Both arguments are supplied by the Windows I/O manager.
// SAFETY: KMDF requires this exported symbol name.
#[unsafe(export_name = "DriverEntry")]
pub unsafe extern "system" fn driver_entry(
    driver: &mut DRIVER_OBJECT,
    registry_path: PCUNICODE_STRING,
) -> NTSTATUS {
    let mut config = WDF_DRIVER_CONFIG {
        Size: WDF_DRIVER_CONFIG_SIZE,
        EvtDriverDeviceAdd: Some(device::evt_driver_device_add),
        ..WDF_DRIVER_CONFIG::default()
    };

    let mut attributes = ObjectAttributes::new(core::ptr::null());
    attributes.evt_cleanup_callback = Some(evt_driver_cleanup);
    let mut driver_handle: WDFDRIVER = core::ptr::null_mut();

    // SAFETY: DriverEntry arguments are valid and all local pointers outlive
    // the framework call.
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDriverCreate,
            driver as PDRIVER_OBJECT,
            registry_path,
            attributes.as_wdf(),
            &mut config,
            &mut driver_handle,
        )
    };
    if !nt_success(status) {
        record_init_status(registry_path, 10, status);
        return status;
    }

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

extern "C" fn evt_driver_cleanup(_object: WDFOBJECT) {
    // Framework child objects own the actual WDF memory and lock lifetimes.
    unsafe { ring::EVENT_RING.reset_for_teardown() };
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
