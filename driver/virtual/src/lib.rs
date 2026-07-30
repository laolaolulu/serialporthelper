// Copyright (c) 2026 laolaolulu.
// License: MIT OR Apache-2.0

//! 为 com-tool 枚举的子 PDO 提供 Ports 类 KMDF 功能驱动。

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

use com_driver_support::{ObjectAttributes, context_type_info};

macro_rules! wdf_size_const {
    ($name:ident, $ty:ty) => {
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
pub struct PortFdoContext {
    port: u16,
    map_created: u8,
}
com_driver_support::declare_context_type!(PortFdoContext);

const GUID_DEVINTERFACE_COMPORT: wdk_sys::GUID = wdk_sys::GUID {
    Data1: 0x86e0d1e0,
    Data2: 0x8089,
    Data3: 0x11d0,
    Data4: [0x9c, 0xe4, 0x08, 0x00, 0x3e, 0x30, 0x1f, 0x73],
};
const FILE_DEVICE_SERIAL_PORT: u32 = 0x001b;
const DEVPKEY_DEVICE_INSTANCE_ID: DEVPROPKEY = DEVPROPKEY {
    fmtid: wdk_sys::GUID {
        Data1: 0x78c34fc8,
        Data2: 0x104a,
        Data3: 0x4aca,
        Data4: [0x9e, 0xa4, 0x52, 0x4d, 0x52, 0x99, 0x6e, 0x57],
    },
    pid: 256,
};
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
pub unsafe extern "system" fn driver_entry(
    driver: &mut DRIVER_OBJECT,
    registry_path: PCUNICODE_STRING,
) -> NTSTATUS {
    let mut config = WDF_DRIVER_CONFIG {
        Size: WDF_DRIVER_CONFIG_SIZE,
        EvtDriverDeviceAdd: Some(evt_device_add),
        ..WDF_DRIVER_CONFIG::default()
    };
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

extern "C" fn evt_device_add(_driver: WDFDRIVER, mut device_init: *mut WDFDEVICE_INIT) -> NTSTATUS {
    record_port_diagnostic("ComVirtualStage", 1);
    if device_init.is_null() {
        record_port_diagnostic("ComVirtualStatus", STATUS_INVALID_PARAMETER as u32);
        return STATUS_INVALID_PARAMETER;
    }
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
    let mut pnp_callbacks = WDF_PNPPOWER_EVENT_CALLBACKS {
        Size: WDF_PNPPOWER_EVENT_CALLBACKS_SIZE,
        EvtDeviceSelfManagedIoInit: Some(evt_self_managed_io_start),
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

    let mut attributes = ObjectAttributes::new(context_type_info!(PortFdoContext));
    attributes.evt_cleanup_callback = Some(evt_device_cleanup);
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
        record_port_diagnostic("ComVirtualStatus", status as u32);
        return status;
    }
    record_port_diagnostic("ComVirtualStage", 3);

    unsafe {
        let context = get_port_fdo_context(device as WDFOBJECT);
        (*context).port = port;
        (*context).map_created = 0;
    }
    let status = unsafe { write_port_name(device, port) };
    if !nt_success(status) {
        record_port_diagnostic("ComVirtualStatus", status as u32);
        return status;
    }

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

    let port_name = com_abi::virtual_port::format_port_number(port);
    let mut link_buffer = [0u16; 32];
    copy_wide(&mut link_buffer, r"\DosDevices\");
    append_wide(&mut link_buffer, &port_name);
    let mut link = unicode_string(&link_buffer);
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

    let status = create_forward_queue(device);
    if !nt_success(status) {
        record_port_diagnostic("ComVirtualStatus", status as u32);
        return status;
    }
    record_port_diagnostic("ComVirtualStage", 8);
    STATUS_SUCCESS
}

extern "C" fn evt_self_managed_io_start(device: WDFDEVICE) -> NTSTATUS {
    let status = notify_bus_ready(device);
    record_port_diagnostic("ComVirtualStatus", status as u32);
    record_port_diagnostic("ComVirtualStage", 9);
    if nt_success(status) {
        let port = unsafe { (*get_port_fdo_context(device as WDFOBJECT)).port };
        let friendly_name_status = unsafe { write_friendly_name(device, port) };
        record_port_diagnostic("ComVirtualFriendlyNameStatus", friendly_name_status as u32);
        println!("[com-virtual] COM{port} ready");
    }
    status
}

/// 写入设备友好名称，便于设备管理器显示 COM 号。
unsafe fn write_friendly_name(device: WDFDEVICE, port: u16) -> NTSTATUS {
    let pdo = unsafe { call_unsafe_wdf_function_binding!(WdfDeviceWdmGetPhysicalDevice, device) };
    if pdo.is_null() {
        return STATUS_INVALID_PARAMETER;
    }

    let mut friendly_name = [0u16; 64];
    copy_wide(&mut friendly_name, "com-virtual (");
    let port_name = com_abi::virtual_port::format_port_number(port);
    append_wide(&mut friendly_name, &port_name);
    append_wide(&mut friendly_name, &[b')' as u16, 0]);
    let length = friendly_name
        .iter()
        .position(|character| *character == 0)
        .unwrap_or(friendly_name.len() - 1);
    unsafe {
        wdk_sys::ntddk::IoSetDevicePropertyData(
            pdo,
            &DEVPKEY_DEVICE_FRIENDLY_NAME,
            0,
            0,
            DEVPROP_TYPE_STRING,
            ((length + 1) * core::mem::size_of::<u16>()) as u32,
            friendly_name.as_mut_ptr().cast(),
        )
    }
}

/// 通知父总线当前端口已完成启动，可以对外报告 Ready。
fn notify_bus_ready(device: WDFDEVICE) -> NTSTATUS {
    unsafe {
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
fn create_forward_queue(device: WDFDEVICE) -> NTSTATUS {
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

extern "C" fn evt_file_create(_device: WDFDEVICE, request: WDFREQUEST, _file: WDFFILEOBJECT) {
    complete(request, STATUS_SUCCESS, 0);
}

extern "C" fn evt_file_close(_file: WDFFILEOBJECT) {}

extern "C" fn evt_forward_read(queue: WDFQUEUE, request: WDFREQUEST, _length: usize) {
    forward(queue, request);
}

extern "C" fn evt_forward_write(queue: WDFQUEUE, request: WDFREQUEST, _length: usize) {
    forward(queue, request);
}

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

extern "C" fn evt_forward_default(queue: WDFQUEUE, request: WDFREQUEST) {
    forward(queue, request);
}

/// 将请求原样发送到默认下层 I/O 目标。
fn forward(queue: WDFQUEUE, request: WDFREQUEST) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        forward_device(device, request);
    }
}

/// 从设备句柄取得默认目标并转发请求。
fn forward_device(device: WDFDEVICE, request: WDFREQUEST) {
    unsafe {
        call_unsafe_wdf_function_binding!(WdfRequestFormatRequestUsingCurrentType, request);
        let target = call_unsafe_wdf_function_binding!(WdfDeviceGetIoTarget, device);
        record_port_diagnostic("ComVirtualTargetNull", target.is_null() as u32);
        let mut options = WDF_REQUEST_SEND_OPTIONS {
            Size: WDF_REQUEST_SEND_OPTIONS_SIZE,
            Flags: _WDF_REQUEST_SEND_OPTIONS_FLAGS::WDF_REQUEST_SEND_OPTION_SEND_AND_FORGET as u32,
            ..WDF_REQUEST_SEND_OPTIONS::default()
        };
        let sent = call_unsafe_wdf_function_binding!(WdfRequestSend, request, target, &mut options);
        record_port_diagnostic("ComVirtualRequestSent", sent as u32);
        if sent == 0 {
            let status = call_unsafe_wdf_function_binding!(WdfRequestGetStatus, request);
            record_port_diagnostic("ComVirtualSendStatus", status as u32);
            complete(request, status, 0);
        }
    }
}

extern "C" fn evt_device_cleanup(object: WDFOBJECT) {
    unsafe {
        let context = get_port_fdo_context(object);
        if (*context).map_created != 0 {
            let _ = remove_serialcomm_map(object.cast(), (*context).port);
        }
    }
}

/// 从 PDO 实例 ID 解析并校验端口号。
unsafe fn read_port_number_from_init(device_init: *mut WDFDEVICE_INIT) -> Option<u16> {
    let physical_device =
        unsafe { call_unsafe_wdf_function_binding!(WdfFdoInitWdmGetPhysicalDevice, device_init) };
    record_port_diagnostic("ComVirtualPhysicalNull", physical_device.is_null() as u32);
    if physical_device.is_null() {
        return None;
    }
    let mut instance_id = [0u16; 256];
    let mut length = 0u32;
    let mut property_type = 0u32;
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
    let used = core::cmp::min(length as usize / 2, instance_id.len());
    record_port_diagnostic("ComVirtualPropertyChars", used as u32);
    for index in 0..4 {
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
    let start = instance_id[..used].windows(3).rposition(|characters| {
        characters[0] == b'C' as u16 && characters[1] == b'O' as u16 && characters[2] == b'M' as u16
    })?;
    let mut port_name = [0u16; PORT_NAME_CHARS];
    for (target, source) in port_name.iter_mut().zip(&instance_id[start..used]) {
        *target = *source;
    }
    parse_port_number(&port_name)
}

/// 将端口启动阶段诊断值写入服务 Parameters 键。
fn record_port_diagnostic(name: &str, value: u32) {
    let service = wide_null("com-virtual");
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

/// 写入设备的 PortName 注册表值。
unsafe fn write_port_name(device: WDFDEVICE, port: u16) -> NTSTATUS {
    let mut key: WDFKEY = null_mut();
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
    let value_buffer = wide_null("PortName");
    let mut value_name = unicode_string(&value_buffer);
    let port_name = com_abi::virtual_port::format_port_number(port);
    let mut value = unicode_string(&port_name);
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
unsafe fn write_serialcomm_map(device: WDFDEVICE, port: u16, port_name: &[u16]) -> NTSTATUS {
    let subkey_buffer = wide_null("SERIALCOMM");
    let mut subkey = unicode_string(&subkey_buffer);
    let mut key: WDFKEY = null_mut();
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
    let value_buffer = serialcomm_value_name(port);
    let mut value_name = unicode_string(&value_buffer);
    let mut value = unicode_string(port_name);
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
unsafe fn remove_serialcomm_map(device: WDFDEVICE, port: u16) -> NTSTATUS {
    let subkey_buffer = wide_null("SERIALCOMM");
    let mut subkey = unicode_string(&subkey_buffer);
    let mut key: WDFKEY = null_mut();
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
    let value_buffer = serialcomm_value_name(port);
    let mut value_name = unicode_string(&value_buffer);
    let status =
        unsafe { call_unsafe_wdf_function_binding!(WdfRegistryRemoveValue, key, &mut value_name) };
    unsafe { call_unsafe_wdf_function_binding!(WdfRegistryClose, key) };
    status
}

/// 构造 SERIALCOMM 使用的设备值名称。
fn serialcomm_value_name(port: u16) -> [u16; 32] {
    let mut value = [0u16; 32];
    copy_wide(&mut value, "com-virtual-");
    let port_name = com_abi::virtual_port::format_port_number(port);
    append_wide(&mut value, &port_name);
    value
}

/// 以指定状态和返回长度完成 WDF 请求。
fn complete(request: WDFREQUEST, status: NTSTATUS, information: usize) {
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestCompleteWithInformation,
            request,
            status,
            information as u64,
        );
    }
}

/// 把 Rust 字符串转换为固定容量 UTF-16 NUL 结尾数组。
fn wide_null(value: &str) -> [u16; 64] {
    let mut output = [0u16; 64];
    copy_wide(&mut output, value);
    output
}

/// 在容量范围内复制 UTF-16 字符串并保留结尾 NUL。
fn copy_wide<const N: usize>(output: &mut [u16; N], value: &str) {
    for (index, ch) in value.encode_utf16().take(N - 1).enumerate() {
        output[index] = ch;
    }
}

/// 把一个固定 UTF-16 片段追加到目标数组末尾。
fn append_wide<const N: usize, const M: usize>(output: &mut [u16; N], value: &[u16; M]) {
    let mut cursor = output.iter().position(|ch| *ch == 0).unwrap_or(N);
    for &ch in value {
        if ch == 0 || cursor == N - 1 {
            break;
        }
        output[cursor] = ch;
        cursor += 1;
    }
}

/// 为现有 UTF-16 缓冲区构造借用式 UNICODE_STRING。
fn unicode_string(buffer: &[u16]) -> UNICODE_STRING {
    let chars = buffer
        .iter()
        .position(|ch| *ch == 0)
        .unwrap_or(buffer.len());
    UNICODE_STRING {
        Length: (chars * 2) as u16,
        MaximumLength: (buffer.len() * 2) as u16,
        Buffer: buffer.as_ptr().cast_mut(),
    }
}
