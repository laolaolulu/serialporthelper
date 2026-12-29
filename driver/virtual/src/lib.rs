//! 模块职责：实现每个虚拟 COM 端口的功能驱动、设备命名、请求转发和注册表映射。

// Copyright (c) 2026 laolaolulu.
// License: MIT OR Apache-2.0

#![no_std]

#[cfg(not(test))]
extern crate wdk_panic;

use core::ptr::null_mut;

use com_abi::virtual_port::{IOCTL_INTERNAL_PORT_READY, PORT_NAME_CHARS, parse_port_number};
use wdk::{nt_success, println};
use wdk_sys::{
    _WDF_DEVICE_IO_TYPE, _WDF_FILEOBJECT_CLASS, _WDF_IO_QUEUE_DISPATCH_TYPE,
    _WDF_REQUEST_SEND_OPTIONS_FLAGS, _WDF_TRI_STATE, DEVPROP_TYPE_STRING, DEVPROPKEY,
    DRIVER_OBJECT, KEY_SET_VALUE, NTSTATUS, PCUNICODE_STRING, PDRIVER_OBJECT,
    PLUGPLAY_REGKEY_DEVICE, REG_DWORD, RTL_REGISTRY_SERVICES, STATUS_INVALID_PARAMETER,
    STATUS_SUCCESS, UNICODE_STRING, WDF_DRIVER_CONFIG, WDF_FILEOBJECT_CONFIG, WDF_IO_QUEUE_CONFIG,
    WDF_NO_OBJECT_ATTRIBUTES, WDF_PNPPOWER_EVENT_CALLBACKS, WDF_REQUEST_SEND_OPTIONS, WDFDEVICE,
    WDFDEVICE_INIT, WDFDRIVER, WDFFILEOBJECT, WDFKEY, WDFOBJECT, WDFQUEUE, WDFREQUEST,
    call_unsafe_wdf_function_binding,
};

use com_support::{ObjectAttributes, context_type_info};

macro_rules! wdf_size_const {
    ($name:ident, $ty:ty) => {
        // 宏生成常量 $name：保存对应 WDF 配置结构的 ABI 字节数。
        const $name: wdk_sys::ULONG = core::mem::size_of::<$ty>() as wdk_sys::ULONG;
    };
}

wdf_size_const!(WDF_DRIVER_CONFIG_SIZE, WDF_DRIVER_CONFIG);
wdf_size_const!(WDF_IO_QUEUE_CONFIG_SIZE, WDF_IO_QUEUE_CONFIG);
wdf_size_const!(WDF_FILEOBJECT_CONFIG_SIZE, WDF_FILEOBJECT_CONFIG);
wdf_size_const!(
    WDF_PNPPOWER_EVENT_CALLBACKS_SIZE,
    WDF_PNPPOWER_EVENT_CALLBACKS
);
wdf_size_const!(WDF_REQUEST_SEND_OPTIONS_SIZE, WDF_REQUEST_SEND_OPTIONS);

/// 每个虚拟串口功能设备保存的端口号和父总线目标。
// 结构体 PortFdoContext：集中表达该模块中的相关数据和行为。
pub struct PortFdoContext {
    port: u16,
    map_created: u8,
    name_timer: wdk_sys::WDFTIMER,
}
com_support::declare_context_type!(PortFdoContext);

// 常量或全局状态 GUID_DEVINTERFACE_COMPORT：保存当前对象的编号、位置或唯一标识。
const GUID_DEVINTERFACE_COMPORT: wdk_sys::GUID = wdk_sys::GUID {
    Data1: 0x86e0d1e0,
    Data2: 0x8089,
    Data3: 0x11d0,
    Data4: [0x9c, 0xe4, 0x08, 0x00, 0x3e, 0x30, 0x1f, 0x73],
};
// 常量或全局状态 FILE_DEVICE_SERIAL_PORT：保存当前对象的编号、位置或唯一标识。
const FILE_DEVICE_SERIAL_PORT: u32 = 0x001b;
// 常量或全局状态 DEVPKEY_DEVICE_INSTANCE_ID：保存当前对象的编号、位置或唯一标识。
const DEVPKEY_DEVICE_INSTANCE_ID: DEVPROPKEY = DEVPROPKEY {
    fmtid: wdk_sys::GUID {
        Data1: 0x78c34fc8,
        Data2: 0x104a,
        Data3: 0x4aca,
        Data4: [0x9e, 0xa4, 0x52, 0x4d, 0x52, 0x99, 0x6e, 0x57],
    },
    pid: 256,
};
// 常量或全局状态 DEVPKEY_DEVICE_FRIENDLY_NAME：保存名称、路径或文本配置值。
const DEVPKEY_DEVICE_FRIENDLY_NAME: DEVPROPKEY = DEVPROPKEY {
    fmtid: wdk_sys::GUID {
        Data1: 0xa45c254e,
        Data2: 0xdf1c,
        Data3: 0x4efd,
        Data4: [0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0],
    },
    pid: 14,
};

#[unsafe(export_name = "DriverEntry")]
// 函数 driver_entry：封装对应处理步骤，并集中管理其状态与错误边界。
pub unsafe extern "system" fn driver_entry(
    driver: &mut DRIVER_OBJECT,
    registry_path: PCUNICODE_STRING,
) -> NTSTATUS {
    // 局部变量 config：保存当前请求、上下文或配置状态。
    let mut config = WDF_DRIVER_CONFIG {
        Size: WDF_DRIVER_CONFIG_SIZE,
        EvtDriverDeviceAdd: Some(evt_device_add),
        ..WDF_DRIVER_CONFIG::default()
    };
    // 局部变量 handle：保存对应的系统资源或同步对象句柄。
    let mut handle: WDFDRIVER = null_mut();
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDriverCreate,
            driver as PDRIVER_OBJECT,
            registry_path,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut config,
            &mut handle,
        )
    }
}

// 函数 evt_device_add：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_device_add(_driver: WDFDRIVER, mut device_init: *mut WDFDEVICE_INIT) -> NTSTATUS {
    record_port_diagnostic("ComVirtualStage", 1);
    if device_init.is_null() {
        record_port_diagnostic("ComVirtualStatus", STATUS_INVALID_PARAMETER as u32);
        return STATUS_INVALID_PARAMETER;
    }
    // 局部变量 port：保存当前对象的编号、位置或唯一标识。
    let Some(port) = (unsafe { read_port_number_from_init(device_init) }) else {
        record_port_diagnostic(
            "ComVirtualStatus",
            wdk_sys::STATUS_OBJECT_NAME_NOT_FOUND as u32,
        );
        return wdk_sys::STATUS_OBJECT_NAME_NOT_FOUND;
    };
    record_port_diagnostic("ComVirtualPort", port as u32);
    record_port_diagnostic("ComVirtualStage", 2);
    unsafe {
        call_unsafe_wdf_function_binding!(WdfDeviceInitSetExclusive, device_init, 1);
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetDeviceType,
            device_init,
            FILE_DEVICE_SERIAL_PORT,
        );
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetIoType,
            device_init,
            _WDF_DEVICE_IO_TYPE::WdfDeviceIoBuffered,
        );
    }
    // 局部变量 pnp_callbacks：保存当前处理步骤所需的中间值。
    let mut pnp_callbacks = WDF_PNPPOWER_EVENT_CALLBACKS {
        Size: WDF_PNPPOWER_EVENT_CALLBACKS_SIZE,
        EvtDeviceSelfManagedIoInit: Some(evt_self_managed_io_start),
        EvtDeviceSelfManagedIoSuspend: Some(evt_suspend_name_check),
        EvtDeviceSelfManagedIoRestart: Some(evt_self_managed_io_start),
        ..WDF_PNPPOWER_EVENT_CALLBACKS::default()
    };
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetPnpPowerEventCallbacks,
            device_init,
            &mut pnp_callbacks,
        );
    }

    // 局部变量 file_config：保存当前请求、上下文或配置状态。
    let mut file_config = WDF_FILEOBJECT_CONFIG {
        Size: WDF_FILEOBJECT_CONFIG_SIZE,
        EvtDeviceFileCreate: Some(evt_file_create),
        EvtFileClose: Some(evt_file_close),
        EvtFileCleanup: None,
        FileObjectClass: _WDF_FILEOBJECT_CLASS::WdfFileObjectWdfCannotUseFsContexts,
        AutoForwardCleanupClose: 1,
    };
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetFileObjectConfig,
            device_init,
            &mut file_config,
            WDF_NO_OBJECT_ATTRIBUTES,
        );
    }

    // 局部变量 attributes：保存当前处理步骤所需的中间值。
    let mut attributes = ObjectAttributes::new(context_type_info!(PortFdoContext));
    attributes.evt_cleanup_callback = Some(evt_device_cleanup);
    // 局部变量 device：保存对应的系统资源或同步对象句柄。
    let mut device: WDFDEVICE = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceCreate,
            &mut device_init,
            attributes.as_wdf(),
            &mut device,
        )
    };
    if !nt_success(status) {
        record_port_diagnostic("ComVirtualStatus", status as u32);
        return status;
    }
    record_port_diagnostic("ComVirtualStage", 3);

    unsafe {
        // 局部变量 context：保存名称、路径或文本配置值。
        let context = get_port_fdo_context(device as WDFOBJECT);
        (*context).port = port;
        (*context).map_created = 0;
    }
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe { write_port_name(device, port) };
    if !nt_success(status) {
        record_port_diagnostic("ComVirtualStatus", status as u32);
        return status;
    }

    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceCreateDeviceInterface,
            device,
            &GUID_DEVINTERFACE_COMPORT,
            null_mut(),
        )
    };
    if !nt_success(status) {
        // The Ports class and COM symbolic link remain functional even when
        // the optional device-interface registration is unavailable.
        record_port_diagnostic("ComVirtualInterfaceStatus", status as u32);
    }
    record_port_diagnostic("ComVirtualStage", 4);

    // 局部变量 port_name：保存名称、路径或文本配置值。
    let port_name = com_abi::virtual_port::format_port_number(port);
    // 局部变量 link_buffer：保存当前处理的二进制数据或缓冲区。
    let mut link_buffer = [0u16; 32];
    com_support::copy_wide(&mut link_buffer, r"\DosDevices\");
    com_support::append_wide(&mut link_buffer, &port_name);
    // 局部变量 link：保存当前处理步骤所需的中间值。
    let mut link = com_support::unicode_string(&link_buffer);
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfDeviceCreateSymbolicLink, device, &mut link)
    };
    if !nt_success(status) {
        record_port_diagnostic("ComVirtualStatus", status as u32);
        return status;
    }
    record_port_diagnostic("ComVirtualStage", 5);

    if nt_success(unsafe { write_serialcomm_map(device, port, &port_name) }) {
        unsafe { (*get_port_fdo_context(device as WDFOBJECT)).map_created = 1 };
    }

    // 局部变量 status：保存操作返回的状态码或结果。
    let status = create_forward_queue(device);
    if !nt_success(status) {
        record_port_diagnostic("ComVirtualStatus", status as u32);
        return status;
    }
    // The Ports class installer can overwrite FriendlyName after START_DEVICE.
    // Use a device-owned passive timer so property access never runs at DISPATCH_LEVEL.
    let mut config = wdk_sys::WDF_TIMER_CONFIG {
        Size: core::mem::size_of::<wdk_sys::WDF_TIMER_CONFIG>() as u32,
        EvtTimerFunc: Some(evt_check_friendly_name),
        AutomaticSerialization: 0,
        ..Default::default()
    };
    let mut attrs = ObjectAttributes::new(null_mut());
    attrs.parent_object = device as WDFOBJECT;
    attrs.execution_level = wdk_sys::_WDF_EXECUTION_LEVEL::WdfExecutionLevelPassive;
    let mut timer: wdk_sys::WDFTIMER = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfTimerCreate, &mut config, attrs.as_wdf(), &mut timer,
        )
    };
    if nt_success(status) {
        unsafe { (*get_port_fdo_context(device as WDFOBJECT)).name_timer = timer };
    } else {
        record_port_diagnostic("ComVirtualNameTimerStatus", status as u32);
    }
    record_port_diagnostic("ComVirtualStage", 8);
    STATUS_SUCCESS
}

// 函数 evt_self_managed_io_start：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_self_managed_io_start(device: WDFDEVICE) -> NTSTATUS {
    // Publish the requested COM name before the bus wakes create_port callers.
    let port = unsafe { (*get_port_fdo_context(device as WDFOBJECT)).port };
    let name_status = unsafe { write_friendly_name(device, port) };
    record_port_diagnostic("ComVirtualFriendlyNameStatus", name_status as u32);
    let timer = unsafe { (*get_port_fdo_context(device as WDFOBJECT)).name_timer };
    if !timer.is_null() {
        // Relative WDF due time in 100 ns units, after the class installer returns.
        let _ = unsafe { call_unsafe_wdf_function_binding!(WdfTimerStart, timer, -20_000_000i64) };
    }
    // A display-name failure must not disable an otherwise usable serial port.
    let status = notify_bus_ready(device);
    record_port_diagnostic("ComVirtualStatus", status as u32);
    record_port_diagnostic("ComVirtualStage", 9);
    if nt_success(status) {
        println!("[com-virtual] COM{port} ready");
    }
    status
}

/// Drain pending property access before the device leaves D0 or is removed.
extern "C" fn evt_suspend_name_check(device: WDFDEVICE) -> NTSTATUS {
    let timer = unsafe { (*get_port_fdo_context(device as WDFOBJECT)).name_timer };
    if !timer.is_null() {
        let _ = unsafe { call_unsafe_wdf_function_binding!(WdfTimerStop, timer, 1) };
    }
    STATUS_SUCCESS
}

/// Reconcile the displayed COM number after the Ports installer runs.
extern "C" fn evt_check_friendly_name(timer: wdk_sys::WDFTIMER) {
    let device = unsafe { call_unsafe_wdf_function_binding!(WdfTimerGetParentObject, timer) };
    let port = unsafe { (*get_port_fdo_context(device)).port };
    let status = unsafe { write_friendly_name(device.cast(), port) };
    record_port_diagnostic("ComVirtualNameCheckStatus", status as u32);
}

// 函数 write_friendly_name：编码或写入目标数据结构。
unsafe fn write_friendly_name(device: WDFDEVICE, port: u16) -> NTSTATUS {
    // 局部变量 pdo：保存当前处理步骤所需的中间值。
    let pdo = unsafe { call_unsafe_wdf_function_binding!(WdfDeviceWdmGetPhysicalDevice, device) };
    if pdo.is_null() {
        return STATUS_INVALID_PARAMETER;
    }

    // 局部变量 friendly_name：保存名称、路径或文本配置值。
    let mut friendly_name = [0u16; 64];
    com_support::copy_wide(&mut friendly_name, "com-virtual (");
    // 局部变量 port_name：保存名称、路径或文本配置值。
    let port_name = com_abi::virtual_port::format_port_number(port);
    com_support::append_wide(&mut friendly_name, &port_name);
    com_support::append_wide(&mut friendly_name, &[b')' as u16, 0]);
    // 局部变量 length：保存长度、数量或容量限制。
    let length = friendly_name
        .iter()
        .position(|character| *character == 0)
        .unwrap_or(friendly_name.len() - 1);
    let mut current = [0u16; 64];
    let mut bytes = 0;
    let mut kind = 0;
    let status = unsafe {
        wdk_sys::ntddk::IoGetDevicePropertyData(
            pdo,
            &DEVPKEY_DEVICE_FRIENDLY_NAME,
            0,
            0,
            core::mem::size_of_val(&current) as u32,
            current.as_mut_ptr().cast(),
            &mut bytes,
            &mut kind,
        )
    };
    if nt_success(status) && kind == DEVPROP_TYPE_STRING && current == friendly_name {
        return STATUS_SUCCESS;
    }
    unsafe {
        wdk_sys::ntddk::IoSetDevicePropertyData(
            pdo,
            &DEVPKEY_DEVICE_FRIENDLY_NAME,
            0,
            wdk_sys::PLUGPLAY_PROPERTY_PERSISTENT,
            DEVPROP_TYPE_STRING,
            ((length + 1) * core::mem::size_of::<u16>()) as u32,
            friendly_name.as_mut_ptr().cast(),
        )
    }
}

/// 通知父总线当前端口已完成启动，可以对外报告 Ready。
// 函数 notify_bus_ready：封装对应处理步骤，并集中管理其状态与错误边界。
fn notify_bus_ready(device: WDFDEVICE) -> NTSTATUS {
    unsafe {
        // 局部变量 target：保存当前处理步骤所需的中间值。
        let target = call_unsafe_wdf_function_binding!(WdfDeviceGetIoTarget, device);
        call_unsafe_wdf_function_binding!(
            WdfIoTargetSendInternalIoctlSynchronously,
            target,
            null_mut(),
            IOCTL_INTERNAL_PORT_READY,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        )
    }
}

/// 创建把未处理 PnP/电源请求转发给下层目标的队列。
// 函数 create_forward_queue：创建并配置对应对象或设备资源。
fn create_forward_queue(device: WDFDEVICE) -> NTSTATUS {
    // 局部变量 config：保存当前请求、上下文或配置状态。
    let mut config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchParallel,
        PowerManaged: _WDF_TRI_STATE::WdfUseDefault,
        DefaultQueue: 1,
        EvtIoDefault: Some(evt_forward_default),
        EvtIoRead: Some(evt_forward_read),
        EvtIoWrite: Some(evt_forward_write),
        EvtIoDeviceControl: Some(evt_forward_ioctl),
        EvtIoInternalDeviceControl: Some(evt_forward_ioctl),
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    config.Settings.Parallel.NumberOfPresentedRequests = u32::MAX;
    // 局部变量 queue：保存对应的系统资源或同步对象句柄。
    let mut queue: WDFQUEUE = null_mut();
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut queue,
        )
    }
}

// 函数 evt_file_create：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_file_create(_device: WDFDEVICE, request: WDFREQUEST, _file: WDFFILEOBJECT) {
    com_support::complete_request(request, STATUS_SUCCESS, 0);
}

// 函数 evt_file_close：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_file_close(_file: WDFFILEOBJECT) {}

// 函数 evt_forward_read：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_forward_read(queue: WDFQUEUE, request: WDFREQUEST, _length: usize) {
    forward(queue, request);
}

// 函数 evt_forward_write：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_forward_write(queue: WDFQUEUE, request: WDFREQUEST, _length: usize) {
    forward(queue, request);
}

// 函数 evt_forward_ioctl：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_forward_ioctl(
    queue: WDFQUEUE,
    request: WDFREQUEST,
    _output: usize,
    _input: usize,
    code: u32,
) {
    record_port_diagnostic("ComVirtualIoctlCode", code);
    forward(queue, request);
}

// 函数 evt_forward_default：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_forward_default(queue: WDFQUEUE, request: WDFREQUEST) {
    forward(queue, request);
}

/// 将请求原样发送到默认下层 I/O 目标。
// 函数 forward：将请求转发到下层设备或目标队列。
fn forward(queue: WDFQUEUE, request: WDFREQUEST) {
    unsafe {
        // 局部变量 device：保存对应的系统资源或同步对象句柄。
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        forward_device(device, request);
    }
}

/// 从设备句柄取得默认目标并转发请求。
// 函数 forward_device：将请求转发到下层设备或目标队列。
fn forward_device(device: WDFDEVICE, request: WDFREQUEST) {
    unsafe {
        call_unsafe_wdf_function_binding!(WdfRequestFormatRequestUsingCurrentType, request);
        // 局部变量 target：保存当前处理步骤所需的中间值。
        let target = call_unsafe_wdf_function_binding!(WdfDeviceGetIoTarget, device);
        record_port_diagnostic("ComVirtualTargetNull", target.is_null() as u32);
        // 局部变量 options：保存当前请求、上下文或配置状态。
        let mut options = WDF_REQUEST_SEND_OPTIONS {
            Size: WDF_REQUEST_SEND_OPTIONS_SIZE,
            Flags: _WDF_REQUEST_SEND_OPTIONS_FLAGS::WDF_REQUEST_SEND_OPTION_SEND_AND_FORGET as u32,
            ..WDF_REQUEST_SEND_OPTIONS::default()
        };
        // 局部变量 sent：保存当前处理步骤所需的中间值。
        let sent = call_unsafe_wdf_function_binding!(WdfRequestSend, request, target, &mut options);
        record_port_diagnostic("ComVirtualRequestSent", sent as u32);
        if sent == 0 {
            // 局部变量 status：保存操作返回的状态码或结果。
            let status = call_unsafe_wdf_function_binding!(WdfRequestGetStatus, request);
            record_port_diagnostic("ComVirtualSendStatus", status as u32);
            com_support::complete_request(request, status, 0);
        }
    }
}

// 函数 evt_device_cleanup：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_device_cleanup(object: WDFOBJECT) {
    unsafe {
        // 局部变量 context：保存名称、路径或文本配置值。
        let context = get_port_fdo_context(object);
        if (*context).map_created != 0 {
            // 局部变量 _：保存当前处理步骤所需的中间值。
            let _ = remove_serialcomm_map(object.cast(), (*context).port);
        }
    }
}

/// 从 PDO 实例 ID 解析并校验端口号。
// 函数 read_port_number_from_init：读取并解析输入数据，返回校验后的结果。
unsafe fn read_port_number_from_init(device_init: *mut WDFDEVICE_INIT) -> Option<u16> {
    // 局部变量 physical_device：保存对应的系统资源或同步对象句柄。
    let physical_device =
        unsafe { call_unsafe_wdf_function_binding!(WdfFdoInitWdmGetPhysicalDevice, device_init) };
    record_port_diagnostic("ComVirtualPhysicalNull", physical_device.is_null() as u32);
    if physical_device.is_null() {
        return None;
    }
    // 局部变量 instance_id：保存当前对象的编号、位置或唯一标识。
    let mut instance_id = [0u16; 256];
    // 局部变量 length：保存长度、数量或容量限制。
    let mut length = 0u32;
    // 局部变量 property_type：保存当前处理步骤所需的中间值。
    let mut property_type = 0u32;
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        wdk_sys::ntddk::IoGetDevicePropertyData(
            physical_device,
            &DEVPKEY_DEVICE_INSTANCE_ID,
            0,
            0,
            core::mem::size_of_val(&instance_id) as u32,
            instance_id.as_mut_ptr().cast(),
            &mut length,
            &mut property_type,
        )
    };
    record_port_diagnostic("ComVirtualPropertyStatus", status as u32);
    record_port_diagnostic("ComVirtualPropertyLength", length);
    record_port_diagnostic("ComVirtualPropertyType", property_type);
    if !nt_success(status) {
        return None;
    }
    // 局部变量 used：保存当前处理步骤所需的中间值。
    let used = core::cmp::min(length as usize / 2, instance_id.len());
    record_port_diagnostic("ComVirtualPropertyChars", used as u32);
    for index in 0..4 {
        // 局部变量 offset：保存当前对象的编号、位置或唯一标识。
        let offset = used.saturating_sub(4) + index;
        record_port_diagnostic(
            match index {
                0 => "ComVirtualTail0",
                1 => "ComVirtualTail1",
                2 => "ComVirtualTail2",
                _ => "ComVirtualTail3",
            },
            instance_id.get(offset).copied().unwrap_or(0) as u32,
        );
    }
    // PnP prefixes a bus-generated path to the PDO instance ID, for example
    // `COMVIRTUAL\PORT\1&2BDD81E9&0&COM9`. Locate the final COM token rather
    // than splitting on the final backslash.
    // 局部变量 start：保存当前处理步骤所需的中间值。
    let start = instance_id[..used].windows(3).rposition(|characters| {
        characters[0] == b'C' as u16 && characters[1] == b'O' as u16 && characters[2] == b'M' as u16
    })?;
    // 局部变量 port_name：保存名称、路径或文本配置值。
    let mut port_name = [0u16; PORT_NAME_CHARS];
    for (target, source) in port_name.iter_mut().zip(&instance_id[start..used]) {
        *target = *source;
    }
    parse_port_number(&port_name)
}

/// 将端口启动阶段诊断值写入服务 Parameters 键。
// 函数 record_port_diagnostic：封装对应处理步骤，并集中管理其状态与错误边界。
fn record_port_diagnostic(name: &str, value: u32) {
    // 局部变量 service：保存对应的系统资源或同步对象句柄。
    let service = com_support::wide_null("com-virtual");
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

/// 写入设备的 PortName 注册表值。
// 函数 write_port_name：编码或写入目标数据结构。
unsafe fn write_port_name(device: WDFDEVICE, port: u16) -> NTSTATUS {
    // 局部变量 key：保存名称、路径或文本配置值。
    let mut key: WDFKEY = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceOpenRegistryKey,
            device,
            PLUGPLAY_REGKEY_DEVICE,
            KEY_SET_VALUE,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut key,
        )
    };
    if !nt_success(status) {
        return status;
    }
    // 局部变量 value_buffer：保存当前处理的二进制数据或缓冲区。
    let value_buffer = com_support::wide_null("PortName");
    // 局部变量 value_name：保存名称、路径或文本配置值。
    let mut value_name = com_support::unicode_string(&value_buffer);
    // 局部变量 port_name：保存名称、路径或文本配置值。
    let port_name = com_abi::virtual_port::format_port_number(port);
    // 局部变量 value：保存名称、路径或文本配置值。
    let mut value = com_support::unicode_string(&port_name);
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRegistryAssignUnicodeString,
            key,
            &mut value_name,
            &mut value,
        )
    };
    unsafe { call_unsafe_wdf_function_binding!(WdfRegistryClose, key) };
    status
}

/// 注册 `HARDWARE\DEVICEMAP\SERIALCOMM` 映射。
// 函数 write_serialcomm_map：编码或写入目标数据结构。
unsafe fn write_serialcomm_map(device: WDFDEVICE, port: u16, port_name: &[u16]) -> NTSTATUS {
    // 局部变量 subkey_buffer：保存当前处理的二进制数据或缓冲区。
    let subkey_buffer = com_support::wide_null("SERIALCOMM");
    // 局部变量 subkey：保存名称、路径或文本配置值。
    let mut subkey = com_support::unicode_string(&subkey_buffer);
    // 局部变量 key：保存名称、路径或文本配置值。
    let mut key: WDFKEY = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceOpenDevicemapKey,
            device,
            &mut subkey,
            KEY_SET_VALUE,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut key,
        )
    };
    if !nt_success(status) {
        return status;
    }
    // 局部变量 value_buffer：保存当前处理的二进制数据或缓冲区。
    let value_buffer = serialcomm_value_name(port);
    // 局部变量 value_name：保存名称、路径或文本配置值。
    let mut value_name = com_support::unicode_string(&value_buffer);
    // 局部变量 value：保存名称、路径或文本配置值。
    let mut value = com_support::unicode_string(port_name);
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRegistryAssignUnicodeString,
            key,
            &mut value_name,
            &mut value,
        )
    };
    unsafe { call_unsafe_wdf_function_binding!(WdfRegistryClose, key) };
    status
}

/// 删除当前端口的 SERIALCOMM 映射。
// 函数 remove_serialcomm_map：移除指定对象并清理关联状态。
unsafe fn remove_serialcomm_map(device: WDFDEVICE, port: u16) -> NTSTATUS {
    // 局部变量 subkey_buffer：保存当前处理的二进制数据或缓冲区。
    let subkey_buffer = com_support::wide_null("SERIALCOMM");
    // 局部变量 subkey：保存名称、路径或文本配置值。
    let mut subkey = com_support::unicode_string(&subkey_buffer);
    // 局部变量 key：保存名称、路径或文本配置值。
    let mut key: WDFKEY = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceOpenDevicemapKey,
            device,
            &mut subkey,
            KEY_SET_VALUE,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut key,
        )
    };
    if !nt_success(status) {
        return status;
    }
    // 局部变量 value_buffer：保存当前处理的二进制数据或缓冲区。
    let value_buffer = serialcomm_value_name(port);
    // 局部变量 value_name：保存名称、路径或文本配置值。
    let mut value_name = com_support::unicode_string(&value_buffer);
    // 局部变量 status：保存操作返回的状态码或结果。
    let status =
        unsafe { call_unsafe_wdf_function_binding!(WdfRegistryRemoveValue, key, &mut value_name) };
    unsafe { call_unsafe_wdf_function_binding!(WdfRegistryClose, key) };
    status
}

/// 构造 SERIALCOMM 使用的设备值名称。
// 函数 serialcomm_value_name：封装对应处理步骤，并集中管理其状态与错误边界。
fn serialcomm_value_name(port: u16) -> [u16; 32] {
    // 局部变量 value：保存名称、路径或文本配置值。
    let mut value = [0u16; 32];
    com_support::copy_wide(&mut value, "com-virtual-");
    // 局部变量 port_name：保存名称、路径或文本配置值。
    let port_name = com_abi::virtual_port::format_port_number(port);
    com_support::append_wide(&mut value, &port_name);
    value
}
