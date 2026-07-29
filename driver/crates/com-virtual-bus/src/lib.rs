// Copyright (c) 2026 laolaolulu.
// License: MIT OR Apache-2.0

//! KMDF serial monitor filter, dynamic virtual serial bus, and Win32 bridges.

#![no_std]

mod child;
mod control;
mod outbound;
mod registry;
mod serial;
mod wdf_compat;
mod wdf_context;

#[cfg(not(test))]
extern crate wdk_panic;

use core::ptr::null_mut;

use wdk::{nt_success, println};
use wdk_sys::{
    DEVICE_REGISTRY_PROPERTY, DRIVER_OBJECT, NTSTATUS, PCUNICODE_STRING, PDRIVER_OBJECT,
    STATUS_INVALID_PARAMETER, STATUS_SUCCESS, WDF_CHILD_LIST_CONFIG, WDF_DRIVER_CONFIG,
    WDF_NO_OBJECT_ATTRIBUTES, WDFCHILDLIST, WDFDEVICE, WDFDEVICE_INIT, WDFDRIVER, WDFMEMORY,
    WDFQUEUE, WDFREQUEST, WDFSPINLOCK, call_unsafe_wdf_function_binding,
};

use crate::serial::SerialSettings;
use crate::wdf_compat::ObjectAttributes;

const WDF_DRIVER_CONFIG_SIZE: u32 = core::mem::size_of::<WDF_DRIVER_CONFIG>() as u32;
const WDF_CHILD_LIST_CONFIG_SIZE: u32 = core::mem::size_of::<WDF_CHILD_LIST_CONFIG>() as u32;

pub struct ChildContext {
    pub port: u16,
    pub instance_id: u64,
    pub rx_memory: WDFMEMORY,
    pub rx_buffer: *mut u8,
    pub rx_lock: WDFSPINLOCK,
    pub rx_head: usize,
    pub rx_count: usize,
    pub pending_reads: WDFQUEUE,
    pub pending_writes: WDFQUEUE,
    pub pending_waits: WDFQUEUE,
    pub settings: SerialSettings,
}
crate::wdf_context::declare_context_type!(ChildContext);

pub struct ControlRequestContext {
    pub port: u16,
    pub polls: u16,
    pub instance_id: u64,
    pub timer: wdk_sys::WDFTIMER,
}
crate::wdf_context::declare_context_type!(ControlRequestContext);

#[unsafe(export_name = "DriverEntry")]
pub unsafe extern "system" fn driver_entry(
    driver: &mut DRIVER_OBJECT,
    registry_path: PCUNICODE_STRING,
) -> NTSTATUS {
    let mut config = WDF_DRIVER_CONFIG {
        Size: WDF_DRIVER_CONFIG_SIZE,
        EvtDriverDeviceAdd: Some(evt_driver_device_add),
        ..WDF_DRIVER_CONFIG::default()
    };
    let mut attributes = ObjectAttributes::new(null_mut());
    attributes.evt_cleanup_callback = Some(com_monitor_core::evt_driver_cleanup);
    let mut driver_handle: WDFDRIVER = null_mut();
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
    let status = unsafe { com_monitor_core::initialize(driver_handle, registry_path) };
    if !nt_success(status) {
        return status;
    }
    let status = unsafe { registry::PORTS.initialize() };
    if !nt_success(status) {
        return status;
    }
    let status = unsafe { outbound::OUTBOUND.initialize() };
    if !nt_success(status) {
        return status;
    }
    let status = unsafe { control::create(driver_handle) };
    if nt_success(status) {
        println!("[com-tool/virtual] control device ready; port list is empty");
    }
    status
}

extern "C" fn evt_driver_device_add(
    driver: WDFDRIVER,
    device_init: *mut WDFDEVICE_INIT,
) -> NTSTATUS {
    if is_virtual_bus(device_init) {
        evt_bus_device_add(driver, device_init)
    } else {
        com_monitor_core::evt_driver_device_add(driver, device_init)
    }
}

fn is_virtual_bus(device_init: *mut WDFDEVICE_INIT) -> bool {
    if device_init.is_null() {
        return false;
    }

    let mut hardware_ids = [0u16; 128];
    let mut required_size = 0u32;
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfFdoInitQueryProperty,
            device_init,
            DEVICE_REGISTRY_PROPERTY::DevicePropertyHardwareID,
            core::mem::size_of_val(&hardware_ids) as u32,
            hardware_ids.as_mut_ptr().cast(),
            &mut required_size,
        )
    };
    if !nt_success(status) {
        return false;
    }

    let used = core::cmp::min(required_size as usize / 2, hardware_ids.len());
    hardware_ids[..used]
        .split(|value| *value == 0)
        .any(|id| eq_ascii_case(id, "ROOT\\COMVIRTUAL_BUS"))
}

fn eq_ascii_case(wide: &[u16], ascii: &str) -> bool {
    wide.len() == ascii.len()
        && wide
            .iter()
            .zip(ascii.bytes())
            .all(|(&left, right)| left <= 0x7f && (left as u8).eq_ignore_ascii_case(&right))
}

extern "C" fn evt_bus_device_add(
    _driver: WDFDRIVER,
    mut device_init: *mut WDFDEVICE_INIT,
) -> NTSTATUS {
    if device_init.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let mut child_config = WDF_CHILD_LIST_CONFIG {
        Size: WDF_CHILD_LIST_CONFIG_SIZE,
        IdentificationDescriptionSize: core::mem::size_of::<child::ChildIdentification>() as u32,
        EvtChildListCreateDevice: Some(child::evt_child_create),
        ..WDF_CHILD_LIST_CONFIG::default()
    };
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfFdoInitSetDefaultChildListConfig,
            device_init,
            &mut child_config,
            WDF_NO_OBJECT_ATTRIBUTES,
        );
    }
    let mut attributes = ObjectAttributes::new(null_mut());
    let mut device: WDFDEVICE = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceCreate,
            &mut device_init,
            attributes.as_wdf(),
            &mut device,
        )
    };
    if !nt_success(status) {
        return status;
    }
    let list: WDFCHILDLIST =
        unsafe { call_unsafe_wdf_function_binding!(WdfFdoGetDefaultChildList, device) };
    unsafe { registry::PORTS.set_child_list(list) };
    println!("[com-tool/virtual] root bus started");
    STATUS_SUCCESS
}

pub(crate) fn complete(request: WDFREQUEST, status: NTSTATUS, information: usize) {
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestCompleteWithInformation,
            request,
            status,
            information as u64,
        );
    }
}
