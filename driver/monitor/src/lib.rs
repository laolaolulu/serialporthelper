//! 模块职责：实现串口监控 KMDF 过滤驱动的入口、上下文类型和公共完成逻辑。

// Copyright (c) 2026 laolaolulu.
// License: MIT OR Apache-2.0

//! KMDF Ports-class upper filter with a Win32 control interface.

#![no_std]

mod control;
mod device;
mod io;
mod ring;

use core::sync::atomic::AtomicU16;

use wdk::{nt_success, println};
use wdk_sys::{
    NTSTATUS, PCUNICODE_STRING, REG_DWORD, RTL_REGISTRY_ABSOLUTE, STATUS_SUCCESS, WDFDRIVER,
    WDFOBJECT, WDFREQUEST, call_unsafe_wdf_function_binding,
};

macro_rules! wdf_size_const {
    ($name:ident, $ty:ty) => {
        // 宏生成常量 $name：保存对应 WDF 配置结构的 ABI 字节数。
        const $name: wdk_sys::ULONG = {
            // 常量或全局状态 SIZE：保存长度、数量或容量限制。
            const SIZE: usize = core::mem::size_of::<$ty>();
            // 编译期断言：确保结构大小能够无损转换为 WDF 使用的 ULONG。
            const { assert!(SIZE <= wdk_sys::ULONG::MAX as usize) };
            SIZE as wdk_sys::ULONG
        };
    };
}

pub(crate) use wdf_size_const;

// 结构体 FilterDeviceContext：集中表达该模块中的相关数据和行为。
pub struct FilterDeviceContext {
    pub port_index: AtomicU16,
}
com_driver_support::declare_context_type!(FilterDeviceContext);

// 结构体 RequestContext：集中表达该模块中的相关数据和行为。
pub struct RequestContext {
    pub process_id: u32,
}
com_driver_support::declare_context_type!(RequestContext);

// 结构体 ClientContext：集中表达该模块中的相关数据和行为。
pub struct ClientContext {
    pub cursor: u64,
}
com_driver_support::declare_context_type_with_name!(ClientContext, get_client_context);

/// Initializes the monitor subsystem after the containing driver created its
/// WDFDRIVER.
///
/// # Safety
///
/// `driver_handle` and `registry_path` must belong to the live containing
/// driver, and this function must be called exactly once before PnP callbacks.
// 函数 initialize：初始化所需资源和运行状态。
pub unsafe fn initialize(driver_handle: WDFDRIVER, registry_path: PCUNICODE_STRING) -> NTSTATUS {
    // SAFETY: DriverEntry is single-threaded and precedes device callbacks.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe { ring::EVENT_RING.initialize() };
    if !nt_success(status) {
        println!("[com-monitor] event ring initialization failed: {status:#010X}");
        record_init_status(registry_path, 20, status);
        return status;
    }

    // SAFETY: The driver and event ring are fully initialized.
    // 局部变量 status：保存操作返回的状态码或结果。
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

// 函数 evt_driver_cleanup：封装对应处理步骤，并集中管理其状态与错误边界。
pub extern "C" fn evt_driver_cleanup(_object: WDFOBJECT) {
    // Do not clear the globally cached WDF handles here. A parent driver's
    // cleanup callback can run before cleanup callbacks for its child filter
    // devices; those callbacks still update EVENT_RING and require its lock.
    // WDF owns and destroys the memory and spin lock after callbacks drain,
    // and the module's static state disappears when the driver unloads.
}

// 函数 evt_driver_device_add：封装对应处理步骤，并集中管理其状态与错误边界。
pub extern "C" fn evt_driver_device_add(
    driver: WDFDRIVER,
    device_init: *mut wdk_sys::WDFDEVICE_INIT,
) -> NTSTATUS {
    device::evt_driver_device_add(driver, device_init)
}

// 函数 complete_request：完成挂起操作并回传状态和结果长度。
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

// 函数 record_init_status：封装对应处理步骤，并集中管理其状态与错误边界。
pub(crate) fn record_init_status(registry_path: PCUNICODE_STRING, stage: u32, status: NTSTATUS) {
    // 局部变量 registry_path：保存名称、路径或文本配置值。
    let Some(registry_path) = (unsafe { registry_path.as_ref() }) else {
        return;
    };
    // 局部变量 path：保存名称、路径或文本配置值。
    let mut path = [0u16; 512];
    // 局部变量 chars：保存当前处理步骤所需的中间值。
    let chars = core::cmp::min(registry_path.Length as usize / 2, path.len() - 1);
    if chars == 0 || registry_path.Buffer.is_null() {
        return;
    }
    // SAFETY: DriverEntry supplies a valid counted registry path.
    unsafe {
        core::ptr::copy_nonoverlapping(registry_path.Buffer, path.as_mut_ptr(), chars);
    }

    // 局部变量 stage_name：保存名称、路径或文本配置值。
    let stage_name = wide_null("ComMonitorInitStage");
    // 局部变量 status_name：保存名称、路径或文本配置值。
    let status_name = wide_null("ComMonitorInitStatus");
    // 局部变量 status_value：保存名称、路径或文本配置值。
    let status_value = status as u32;
    // SAFETY: All strings are null-terminated, and value pointers are valid
    // for the duration of each synchronous registry call.
    unsafe {
        // 局部变量 _：保存当前处理步骤所需的中间值。
        let _ = wdk_sys::ntddk::RtlWriteRegistryValue(
            RTL_REGISTRY_ABSOLUTE,
            path.as_ptr(),
            stage_name.as_ptr(),
            REG_DWORD,
            (&raw const stage).cast_mut().cast(),
            core::mem::size_of::<u32>() as u32,
        );
        // 局部变量 _：保存当前处理步骤所需的中间值。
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

// 函数 wide_null：封装对应处理步骤，并集中管理其状态与错误边界。
fn wide_null(value: &str) -> [u16; 64] {
    // 局部变量 output：保存当前处理的二进制数据或缓冲区。
    let mut output = [0u16; 64];
    for (index, ch) in value.encode_utf16().take(output.len() - 1).enumerate() {
        output[index] = ch;
    }
    output
}
