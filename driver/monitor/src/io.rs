//! 模块职责：拦截串口读写请求，将数据复制到监控事件环并把原请求继续下发。

//! Serial data interception and transparent request forwarding.

use core::cmp::min;
use core::ptr::null_mut;
use core::sync::atomic::Ordering;

use wdk::nt_success;
use wdk_sys::{
    _WDF_IO_QUEUE_DISPATCH_TYPE, _WDF_REQUEST_SEND_OPTIONS_FLAGS, _WDF_TRI_STATE, NTSTATUS, PVOID,
    STATUS_SUCCESS, WDF_IO_QUEUE_CONFIG, WDF_NO_OBJECT_ATTRIBUTES, WDF_REQUEST_COMPLETION_PARAMS,
    WDF_REQUEST_SEND_OPTIONS, WDFDEVICE, WDFIOTARGET, WDFOBJECT, WDFQUEUE, WDFREQUEST,
    call_unsafe_wdf_function_binding,
};

use crate::ring::EVENT_RING;
use crate::{complete_request, get_filter_device_context, get_request_context};
use com_abi::monitor::{Direction, MAX_PAYLOAD};

crate::wdf_size_const!(WDF_IO_QUEUE_CONFIG_SIZE, WDF_IO_QUEUE_CONFIG);
crate::wdf_size_const!(WDF_REQUEST_SEND_OPTIONS_SIZE, WDF_REQUEST_SEND_OPTIONS);

// 函数 create_filter_queue：创建并配置对应对象或设备资源。
pub(crate) fn create_filter_queue(device: WDFDEVICE) -> NTSTATUS {
    // 局部变量 config：保存当前请求、上下文或配置状态。
    let mut config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchParallel,
        PowerManaged: _WDF_TRI_STATE::WdfUseDefault,
        DefaultQueue: 1,
        EvtIoRead: Some(evt_io_read),
        EvtIoWrite: Some(evt_io_write),
        EvtIoDeviceControl: Some(evt_io_ioctl),
        EvtIoInternalDeviceControl: Some(evt_io_ioctl),
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    config.Settings.Parallel.NumberOfPresentedRequests = u32::MAX;
    // 局部变量 queue：保存对应的系统资源或同步对象句柄。
    let mut queue: WDFQUEUE = null_mut();
    // SAFETY: device is live and local pointers outlive this call.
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

// 函数 evt_io_ioctl：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_io_ioctl(
    queue: WDFQUEUE,
    request: WDFREQUEST,
    _output_length: usize,
    _input_length: usize,
    _control_code: u32,
) {
    unsafe {
        // 局部变量 device：保存对应的系统资源或同步对象句柄。
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        forward_request(device, request);
    }
}

// 函数 evt_io_read：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_io_read(queue: WDFQUEUE, request: WDFREQUEST, _length: usize) {
    unsafe {
        // 局部变量 device：保存对应的系统资源或同步对象句柄。
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        // 局部变量 port：保存当前对象的编号、位置或唯一标识。
        let port = device_port_index(device);
        if port != 0 && EVENT_RING.is_monitored(port) {
            // 局部变量 request_context：保存名称、路径或文本配置值。
            let request_context = get_request_context(request as WDFOBJECT);
            (*request_context).process_id = current_process_id();
            forward_with_read_completion(device, request);
        } else {
            forward_request(device, request);
        }
    }
}

// 函数 evt_io_write：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_io_write(queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    unsafe {
        // 局部变量 device：保存对应的系统资源或同步对象句柄。
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        capture_write(device, request, length);
        forward_request(device, request);
    }
}

// 函数 capture_write：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn capture_write(device: WDFDEVICE, request: WDFREQUEST, length: usize) {
    // 局部变量 port：保存当前对象的编号、位置或唯一标识。
    let port = unsafe { device_port_index(device) };
    if port == 0 || !(unsafe { EVENT_RING.is_monitored(port) }) {
        return;
    }
    if length == 0 {
        // 局部变量 appended：保存当前处理步骤所需的中间值。
        let appended = unsafe {
            EVENT_RING.append(
                Direction::Tx,
                port,
                current_process_id(),
                STATUS_SUCCESS,
                null_mut(),
                0,
            )
        };
        if appended {
            // SAFETY: The ring write is complete and no ring-state borrow is live.
            unsafe { crate::control::complete_pending_reads() };
        }
        return;
    }

    // 局部变量 capture_size：保存长度、数量或容量限制。
    let capture_size = min(length, MAX_PAYLOAD);
    // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
    let mut buffer: PVOID = null_mut();
    // SAFETY: The request is owned here and capture_size does not exceed it.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveInputBuffer,
            request,
            capture_size,
            &mut buffer,
            null_mut(),
        )
    };
    if nt_success(status) {
        // SAFETY: The input buffer remains valid until the request is sent.
        // 局部变量 appended：保存当前处理步骤所需的中间值。
        let appended = unsafe {
            EVENT_RING.append(
                Direction::Tx,
                port,
                current_process_id(),
                STATUS_SUCCESS,
                buffer.cast(),
                length,
            )
        };
        if appended {
            // SAFETY: The ring write is complete and no ring-state borrow is live.
            unsafe { crate::control::complete_pending_reads() };
        }
    }
}

// 函数 read_completion：读取并解析输入数据，返回校验后的结果。
unsafe extern "C" fn read_completion(
    request: WDFREQUEST,
    _target: WDFIOTARGET,
    _parameters: *mut WDF_REQUEST_COMPLETION_PARAMS,
    context: PVOID,
) {
    // 局部变量 device：保存对应的系统资源或同步对象句柄。
    let device = context.cast();
    // SAFETY: The completion context is the live parent device handle.
    // 局部变量 port：保存当前对象的编号、位置或唯一标识。
    let port = unsafe { device_port_index(device) };
    // SAFETY: Request remains valid until this routine completes it.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetStatus, request) };
    // SAFETY: Information is valid after lower-target completion.
    // 局部变量 information：保存当前处理步骤所需的中间值。
    let information =
        unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetInformation, request) as usize };

    if nt_success(status)
        && information != 0
        && port != 0
        && unsafe { EVENT_RING.is_monitored(port) }
    {
        // 局部变量 capture_size：保存长度、数量或容量限制。
        let capture_size = min(information, MAX_PAYLOAD);
        // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
        let mut buffer: PVOID = null_mut();
        // SAFETY: Lower driver completed successfully with `information` bytes.
        // 局部变量 retrieve：保存当前处理步骤所需的中间值。
        let retrieve = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfRequestRetrieveOutputBuffer,
                request,
                capture_size,
                &mut buffer,
                null_mut(),
            )
        };
        if nt_success(retrieve) {
            // SAFETY: Device request objects were configured with RequestContext.
            // 局部变量 request_context：保存名称、路径或文本配置值。
            let request_context = unsafe { get_request_context(request as WDFOBJECT) };
            // 局部变量 process_id：保存当前对象的编号、位置或唯一标识。
            let process_id = unsafe { (*request_context).process_id };
            // SAFETY: Output buffer remains valid during completion.
            // 局部变量 appended：保存当前处理步骤所需的中间值。
            let appended = unsafe {
                EVENT_RING.append(
                    Direction::Rx,
                    port,
                    process_id,
                    status,
                    buffer.cast(),
                    information,
                )
            };
            if appended {
                // SAFETY: The ring write is complete and no ring-state borrow is live.
                unsafe { crate::control::complete_pending_reads() };
            }
        }
    }
    complete_request(request, status, information);
}

// 函数 forward_with_read_completion：将请求转发到下层设备或目标队列。
unsafe fn forward_with_read_completion(device: WDFDEVICE, request: WDFREQUEST) {
    // SAFETY: Request is owned by this queue callback.
    unsafe {
        call_unsafe_wdf_function_binding!(WdfRequestFormatRequestUsingCurrentType, request);
        call_unsafe_wdf_function_binding!(
            WdfRequestSetCompletionRoutine,
            request,
            Some(read_completion),
            device.cast(),
        );
    }
    // SAFETY: The default I/O target is the next-lower stack device.
    // 局部变量 target：保存当前处理步骤所需的中间值。
    let target = unsafe { call_unsafe_wdf_function_binding!(WdfDeviceGetIoTarget, device) };
    // SAFETY: Request was formatted and completion is installed.
    // 局部变量 sent：保存当前处理步骤所需的中间值。
    let sent =
        unsafe { call_unsafe_wdf_function_binding!(WdfRequestSend, request, target, null_mut()) };
    if sent == 0 {
        // SAFETY: Failed send leaves ownership with this driver.
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetStatus, request) };
        complete_request(request, status, 0);
    }
}

// 函数 forward_request：将请求转发到下层设备或目标队列。
unsafe fn forward_request(device: WDFDEVICE, request: WDFREQUEST) {
    // SAFETY: Request is owned by this queue callback.
    unsafe {
        call_unsafe_wdf_function_binding!(WdfRequestFormatRequestUsingCurrentType, request);
    }
    // 局部变量 options：保存当前请求、上下文或配置状态。
    let mut options = WDF_REQUEST_SEND_OPTIONS {
        Size: WDF_REQUEST_SEND_OPTIONS_SIZE,
        Flags: _WDF_REQUEST_SEND_OPTIONS_FLAGS::WDF_REQUEST_SEND_OPTION_SEND_AND_FORGET as u32,
        ..WDF_REQUEST_SEND_OPTIONS::default()
    };
    // SAFETY: The default I/O target is the next-lower stack device.
    // 局部变量 target：保存当前处理步骤所需的中间值。
    let target = unsafe { call_unsafe_wdf_function_binding!(WdfDeviceGetIoTarget, device) };
    // SAFETY: Send-and-forget transfers completion ownership to the framework.
    // 局部变量 sent：保存当前处理步骤所需的中间值。
    let sent =
        unsafe { call_unsafe_wdf_function_binding!(WdfRequestSend, request, target, &mut options) };
    if sent == 0 {
        // SAFETY: Failed send leaves ownership with this driver.
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetStatus, request) };
        complete_request(request, status, 0);
    }
}

// 函数 device_port_index：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn device_port_index(device: WDFDEVICE) -> u16 {
    // SAFETY: Filter devices are created with FilterDeviceContext.
    // 局部变量 context：保存名称、路径或文本配置值。
    let context = unsafe { get_filter_device_context(device as WDFOBJECT) };
    // SAFETY: Context remains live with its device.
    unsafe { (*context).port_index.load(Ordering::Acquire) }
}

// 函数 current_process_id：封装对应处理步骤，并集中管理其状态与错误边界。
fn current_process_id() -> u32 {
    // SAFETY: Kernel routine returns the current process identifier.
    unsafe { PsGetCurrentProcessId() as usize as u32 }
}

unsafe extern "system" {
    // 函数 PsGetCurrentProcessId：封装对应处理步骤，并集中管理其状态与错误边界。
    fn PsGetCurrentProcessId() -> *mut core::ffi::c_void;
}
