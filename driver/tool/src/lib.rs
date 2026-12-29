//! 模块职责：实现虚拟串口总线驱动入口、子设备枚举和初始化诊断。

// Copyright (c) 2026 laolaolulu.
// License: MIT OR Apache-2.0

#![no_std]

mod child;
mod control;
mod outbound;
mod registry;
mod serial;

#[cfg(not(test))]
extern crate wdk_panic;

use core::ptr::null_mut;
use core::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use wdk::{nt_success, println};
use wdk_sys::{
    DEVICE_REGISTRY_PROPERTY, DRIVER_OBJECT, KEY_READ, NTSTATUS, PCUNICODE_STRING, PDRIVER_OBJECT,
    PLUGPLAY_REGKEY_DEVICE, REG_DWORD, RTL_REGISTRY_SERVICES, STATUS_INVALID_PARAMETER,
    STATUS_SUCCESS, UNICODE_STRING, WDF_CHILD_LIST_CONFIG, WDF_DRIVER_CONFIG,
    WDF_NO_OBJECT_ATTRIBUTES, WDFCHILDLIST, WDFDEVICE, WDFDEVICE_INIT, WDFDRIVER, WDFKEY,
    WDFMEMORY, WDFQUEUE, WDFREQUEST, WDFSPINLOCK, call_unsafe_wdf_function_binding,
};

use crate::serial::SerialSettings;
use com_support::ObjectAttributes;

// 常量或全局状态 WDF_DRIVER_CONFIG_SIZE：保存长度、数量或容量限制。
const WDF_DRIVER_CONFIG_SIZE: u32 = core::mem::size_of::<WDF_DRIVER_CONFIG>() as u32;
// 常量或全局状态 WDF_CHILD_LIST_CONFIG_SIZE：保存长度、数量或容量限制。
const WDF_CHILD_LIST_CONFIG_SIZE: u32 = core::mem::size_of::<WDF_CHILD_LIST_CONFIG>() as u32;
// 常量或全局状态 DEVICE_ADD_COUNT：保存长度、数量或容量限制。
static DEVICE_ADD_COUNT: AtomicU32 = AtomicU32::new(0);

// 结构体 ChildContext：集中表达该模块中的相关数据和行为。
pub struct ChildContext {
    pub port: u16,
    pub port_name_seeded: AtomicU8,
    pub removed: AtomicU8,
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
com_support::declare_context_type!(ChildContext);

// 结构体 ControlRequestContext：集中表达该模块中的相关数据和行为。
pub struct ControlRequestContext {
    pub port: u16,
    pub polls: u16,
    pub instance_id: u64,
    pub timer: wdk_sys::WDFTIMER,
}
com_support::declare_context_type!(ControlRequestContext);

#[unsafe(export_name = "DriverEntry")]
// 函数 driver_entry：封装对应处理步骤，并集中管理其状态与错误边界。
pub unsafe extern "system" fn driver_entry(
    driver: &mut DRIVER_OBJECT,
    registry_path: PCUNICODE_STRING,
) -> NTSTATUS {
    // 局部变量 config：保存当前请求、上下文或配置状态。
    let mut config = WDF_DRIVER_CONFIG {
        Size: WDF_DRIVER_CONFIG_SIZE,
        EvtDriverDeviceAdd: Some(evt_driver_device_add),
        ..WDF_DRIVER_CONFIG::default()
    };
    // 局部变量 attributes：保存当前处理步骤所需的中间值。
    let mut attributes = ObjectAttributes::new(null_mut());
    attributes.evt_cleanup_callback = Some(com_monitor::evt_driver_cleanup);
    // 局部变量 driver_handle：保存对应的系统资源或同步对象句柄。
    let mut driver_handle: WDFDRIVER = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe { com_monitor::initialize(driver_handle, registry_path) };
    if !nt_success(status) {
        unsafe { com_monitor::lifetime::delete_controls() };
        return status;
    }
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe { registry::PORTS.initialize() };
    if !nt_success(status) {
        unsafe { com_monitor::lifetime::delete_controls() };
        return status;
    }
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe { outbound::OUTBOUND.initialize() };
    if !nt_success(status) {
        unsafe { com_monitor::lifetime::delete_controls() };
        return status;
    }
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe { control::create(driver_handle) };
    if nt_success(status) {
        println!("[com-tool/virtual] control device ready; port list is empty");
    } else {
        unsafe { com_monitor::lifetime::delete_controls() };
    }
    status
}

// 函数 evt_driver_device_add：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_driver_device_add(
    driver: WDFDRIVER,
    device_init: *mut WDFDEVICE_INIT,
) -> NTSTATUS {
    // 局部变量 add_index：保存当前对象的编号、位置或唯一标识。
    let add_index = DEVICE_ADD_COUNT.fetch_add(1, Ordering::AcqRel);
    record_bus_diagnostic("ComToolDeviceAddCount", add_index + 1);
    // 局部变量 use_bus：保存当前处理步骤所需的中间值。
    let use_bus = is_virtual_bus(device_init) || add_index == 0;
    record_bus_diagnostic("ComToolDeviceAddIsBus", use_bus as u32);
    if use_bus {
        evt_bus_device_add(driver, device_init)
    } else {
        com_monitor::evt_driver_device_add(driver, device_init)
    }
}

// 函数 is_virtual_bus：检查输入或当前状态是否满足约束。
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

// 函数 device_registry_value_contains：封装对应处理步骤，并集中管理其状态与错误边界。
fn device_registry_value_contains(
    device_init: *mut WDFDEVICE_INIT,
    value_name: &str,
    expected: &str,
) -> bool {
    // 局部变量 key：保存名称、路径或文本配置值。
    let mut key: WDFKEY = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 name_buffer：保存当前处理的二进制数据或缓冲区。
    let mut name_buffer = [0u16; 32];
    for (target, source) in name_buffer.iter_mut().zip(value_name.bytes()) {
        *target = source as u16;
    }
    // 局部变量 name：保存名称、路径或文本配置值。
    let name = UNICODE_STRING {
        Length: (value_name.len() * 2) as u16,
        MaximumLength: ((value_name.len() + 1) * 2) as u16,
        Buffer: name_buffer.as_mut_ptr(),
    };
    // 局部变量 value：保存名称、路径或文本配置值。
    let mut value = [0u16; 128];
    // 局部变量 value_length：保存长度、数量或容量限制。
    let mut value_length = 0u32;
    // 局部变量 value_type：保存当前处理步骤所需的中间值。
    let mut value_type = 0u32;
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 used：保存当前处理步骤所需的中间值。
    let used = core::cmp::min(value_length as usize / 2, value.len());
    value[..used]
        .split(|item| *item == 0)
        .any(|item| eq_ascii_case(item, expected))
}

// 函数 device_property_contains：封装对应处理步骤，并集中管理其状态与错误边界。
fn device_property_contains(
    device_init: *mut WDFDEVICE_INIT,
    property: DEVICE_REGISTRY_PROPERTY::Type,
    expected: &str,
) -> bool {
    // 局部变量 physical_device：保存对应的系统资源或同步对象句柄。
    let physical_device =
        unsafe { call_unsafe_wdf_function_binding!(WdfFdoInitWdmGetPhysicalDevice, device_init) };
    if physical_device.is_null() {
        return false;
    }
    // 局部变量 hardware_ids：保存当前处理步骤所需的中间值。
    let mut hardware_ids = [0u16; 128];
    // 局部变量 required_size：保存长度、数量或容量限制。
    let mut required_size = 0u32;
    // 局部变量 status：保存操作返回的状态码或结果。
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

    // 局部变量 used：保存当前处理步骤所需的中间值。
    let used = core::cmp::min(required_size as usize / 2, hardware_ids.len());
    hardware_ids[..used]
        .split(|value| *value == 0)
        .any(|id| eq_ascii_case(id, expected))
}

// 函数 eq_ascii_case：封装对应处理步骤，并集中管理其状态与错误边界。
fn eq_ascii_case(wide: &[u16], ascii: &str) -> bool {
    wide.len() == ascii.len()
        && wide
            .iter()
            .zip(ascii.bytes())
            .all(|(&left, right)| left <= 0x7f && (left as u8).eq_ignore_ascii_case(&right))
}

// 函数 evt_bus_device_add：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_bus_device_add(
    _driver: WDFDRIVER,
    mut device_init: *mut WDFDEVICE_INIT,
) -> NTSTATUS {
    if device_init.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    // 局部变量 child_config：保存当前请求、上下文或配置状态。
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
    // 局部变量 attributes：保存当前处理步骤所需的中间值。
    let mut attributes = ObjectAttributes::new(null_mut());
    attributes.evt_cleanup_callback = Some(evt_bus_cleanup);
    // 局部变量 device：保存对应的系统资源或同步对象句柄。
    let mut device: WDFDEVICE = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
    if !com_monitor::lifetime::acquire() {
        return wdk_sys::STATUS_DELETE_PENDING;
    }
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceCreate,
            &mut device_init,
            attributes.as_wdf(),
            &mut device,
        )
    };
    if !nt_success(status) {
        unsafe { com_monitor::lifetime::release() };
        record_bus_diagnostic("ComToolBusCreateStatus", status as u32);
        return status;
    }
    // 局部变量 list：保存当前处理步骤所需的中间值。
    let list: WDFCHILDLIST =
        unsafe { call_unsafe_wdf_function_binding!(WdfFdoGetDefaultChildList, device) };
    record_bus_diagnostic("ComToolChildListNull", list.is_null() as u32);
    unsafe { registry::PORTS.set_child_list(list) };
    println!("[com-tool/virtual] root bus started");
    STATUS_SUCCESS
}

// 函数 record_bus_diagnostic：封装对应处理步骤，并集中管理其状态与错误边界。
pub(crate) fn record_bus_diagnostic(name: &str, value: u32) {
    // 局部变量 service：保存对应的系统资源或同步对象句柄。
    let service = com_support::wide_null("com-tool");
    // 局部变量 value_name：保存名称、路径或文本配置值。
    let value_name = com_support::wide_null(name);
    unsafe {
        // 局部变量 _：保存当前处理步骤所需的中间值。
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


// 函数 complete：完成挂起操作并回传状态和结果长度。
pub(crate) use com_support::complete_request as complete;

extern "C" fn evt_bus_cleanup(_object: wdk_sys::WDFOBJECT) {
    unsafe {
        registry::PORTS.set_child_list(null_mut());
        com_monitor::lifetime::release();
    }
}
