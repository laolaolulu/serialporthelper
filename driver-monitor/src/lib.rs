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
    DRIVER_OBJECT, NTSTATUS, PCUNICODE_STRING, PDRIVER_OBJECT, STATUS_SUCCESS, WDF_DRIVER_CONFIG,
    WDFDRIVER, WDFOBJECT, WDFREQUEST, call_unsafe_wdf_function_binding,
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
        return status;
    }

    // SAFETY: DriverEntry is single-threaded and precedes device callbacks.
    let status = unsafe { ring::EVENT_RING.initialize() };
    if !nt_success(status) {
        println!("[com-monitor] event ring initialization failed: {status:#010X}");
        return status;
    }

    // SAFETY: The driver and event ring are fully initialized.
    let status = unsafe { control::create(driver_handle) };
    if !nt_success(status) {
        println!("[com-monitor] control device creation failed: {status:#010X}");
        return status;
    }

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
