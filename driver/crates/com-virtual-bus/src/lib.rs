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
use core::sync::atomic::{AtomicU32, Ordering};

use wdk::{nt_success, println};
use wdk_sys::{
    DEVICE_REGISTRY_PROPERTY, DRIVER_OBJECT, KEY_READ, NTSTATUS, PCUNICODE_STRING,
    PDRIVER_OBJECT, PLUGPLAY_REGKEY_DEVICE, REG_DWORD, RTL_REGISTRY_SERVICES,
    STATUS_INVALID_PARAMETER, STATUS_SUCCESS, UNICODE_STRING, WDF_CHILD_LIST_CONFIG,
    WDF_DRIVER_CONFIG, WDF_NO_OBJECT_ATTRIBUTES, WDFCHILDLIST, WDFDEVICE, WDFDEVICE_INIT,
    WDFDRIVER, WDFKEY, WDFMEMORY, WDFQUEUE, WDFREQUEST, WDFSPINLOCK,
    call_unsafe_wdf_function_binding,
};

use crate::serial::SerialSettings;
use crate::wdf_compat::ObjectAttributes;

const WDF_DRIVER_CONFIG_SIZE: u32 = core::mem::size_of::<WDF_DRIVER_CONFIG>() as u32;
const WDF_CHILD_LIST_CONFIG_SIZE: u32 = core::mem::size_of::<WDF_CHILD_LIST_CONFIG>() as u32;
static DEVICE_ADD_COUNT: AtomicU32 = AtomicU32::new(0);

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
    let add_index = DEVICE_ADD_COUNT.fetch_add(1, Ordering::AcqRel);
    record_bus_diagnostic("ComToolDeviceAddCount", add_index + 1);
    let use_bus = is_virtual_bus(device_init) || add_index == 0;
    record_bus_diagnostic("ComToolDeviceAddIsBus", use_bus as u32);
    if use_bus {
        evt_bus_device_add(driver, device_init)
    } else {
        com_monitor_core::evt_driver_device_add(driver, device_init)
    }
}

fn is_virtual_bus(device_init: *mut WDFDEVICE_INIT) -> bool {
    if device_init.is_null() {
        return false;
    }

    // The root bus owns the com-tool service. Ports-class devices only have
    // com-tool on their filter stack and retain their function-driver service
    // (for example serial or com-virtual), making this the most reliable
    // distinction during EvtDeviceAdd.
    if device_registry_value_contains(device_init, "Service", "com-tool") {
        return true;
    }
    if device_registry_value_contains(device_init, "HardwareID", "ROOT\\COMVIRTUAL_BUS") {
        return true;
    }
    if device_property_contains(
        device_init,
        DEVICE_REGISTRY_PROPERTY::DevicePropertyHardwareID,
        "ROOT\\COMVIRTUAL_BUS",
    ) {
        return true;
    }

    // Root-enumerated devices installed through SetupAPI/DevCon may expose
    // their generated instance ID before HardwareID is queryable from the
    // WDFDEVICE_INIT. The same service is otherwise attached only as a Ports
    // class upper filter, so the System class is an unambiguous bus fallback.
    device_property_contains(
        device_init,
        DEVICE_REGISTRY_PROPERTY::DevicePropertyClassName,
        "System",
    )
}

fn device_registry_value_contains(
    device_init: *mut WDFDEVICE_INIT,
    value_name: &str,
    expected: &str,
) -> bool {
    let mut key: WDFKEY = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfFdoInitOpenRegistryKey,
            device_init,
            PLUGPLAY_REGKEY_DEVICE,
            KEY_READ,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut key,
        )
    };
    if !nt_success(status) || key.is_null() {
        return false;
    }

    if value_name.len() > 31 {
        unsafe { call_unsafe_wdf_function_binding!(WdfRegistryClose, key) };
        return false;
    }
    let mut name_buffer = [0u16; 32];
    for (target, source) in name_buffer.iter_mut().zip(value_name.bytes()) {
        *target = source as u16;
    }
    let name = UNICODE_STRING {
        Length: (value_name.len() * 2) as u16,
        MaximumLength: ((value_name.len() + 1) * 2) as u16,
        Buffer: name_buffer.as_mut_ptr(),
    };
    let mut value = [0u16; 128];
    let mut value_length = 0u32;
    let mut value_type = 0u32;
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRegistryQueryValue,
            key,
            &name,
            core::mem::size_of_val(&value) as u32,
            value.as_mut_ptr().cast(),
            &mut value_length,
            &mut value_type,
        )
    };
    unsafe { call_unsafe_wdf_function_binding!(WdfRegistryClose, key) };
    if !nt_success(status) {
        return false;
    }
    let used = core::cmp::min(value_length as usize / 2, value.len());
    value[..used]
        .split(|item| *item == 0)
        .any(|item| eq_ascii_case(item, expected))
}

fn device_property_contains(
    device_init: *mut WDFDEVICE_INIT,
    property: DEVICE_REGISTRY_PROPERTY::Type,
    expected: &str,
) -> bool {
    let physical_device = unsafe {
        call_unsafe_wdf_function_binding!(WdfFdoInitWdmGetPhysicalDevice, device_init)
    };
    if physical_device.is_null() {
        return false;
    }
    let mut hardware_ids = [0u16; 128];
    let mut required_size = 0u32;
    let status = unsafe {
        wdk_sys::ntddk::IoGetDeviceProperty(
            physical_device,
            property,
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
        .any(|id| eq_ascii_case(id, expected))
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
        record_bus_diagnostic("ComToolBusCreateStatus", status as u32);
        return status;
    }
    let list: WDFCHILDLIST =
        unsafe { call_unsafe_wdf_function_binding!(WdfFdoGetDefaultChildList, device) };
    record_bus_diagnostic("ComToolChildListNull", list.is_null() as u32);
    unsafe { registry::PORTS.set_child_list(list) };
    println!("[com-tool/virtual] root bus started");
    STATUS_SUCCESS
}

pub(crate) fn record_bus_diagnostic(name: &str, value: u32) {
    let service = wide_null("com-tool");
    let value_name = wide_null(name);
    unsafe {
        let _ = wdk_sys::ntddk::RtlWriteRegistryValue(
            RTL_REGISTRY_SERVICES,
            service.as_ptr(),
            value_name.as_ptr(),
            REG_DWORD,
            (&raw const value).cast_mut().cast(),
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
