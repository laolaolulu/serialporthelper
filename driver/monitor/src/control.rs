//! 模块职责：创建监控控制设备并处理端口配置、状态查询和挂起读取请求。

//! KMDF control device exposed to standard Win32 file APIs.

use core::mem::size_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

use wdk::{nt_success, println};
use wdk_sys::{
    _WDF_DEVICE_IO_TYPE, _WDF_FILEOBJECT_CLASS, _WDF_IO_QUEUE_DISPATCH_TYPE, _WDF_TRI_STATE,
    NTSTATUS, PCUNICODE_STRING, PVOID, STATUS_BUFFER_TOO_SMALL, STATUS_CANCELLED,
    STATUS_INVALID_DEVICE_REQUEST, STATUS_INVALID_PARAMETER, STATUS_NO_MORE_ENTRIES,
    STATUS_SUCCESS, UNICODE_STRING, WDF_FILEOBJECT_CONFIG, WDF_IO_QUEUE_CONFIG,
    WDF_NO_OBJECT_ATTRIBUTES, WDFDEVICE, WDFDRIVER, WDFFILEOBJECT, WDFOBJECT, WDFQUEUE, WDFREQUEST,
    call_unsafe_wdf_function_binding,
};

use crate::ring::EVENT_RING;
use crate::{complete_request, get_client_context, record_init_status};
use com_abi::monitor::{
    EventHeader, IOCTL_ADD_PORT, IOCTL_QUERY_PORTS, IOCTL_REMOVE_PORT, PortList, PortName,
    parse_port_index,
};
use com_driver_support::{ObjectAttributes, Request, context_type_info};

crate::wdf_size_const!(WDF_IO_QUEUE_CONFIG_SIZE, WDF_IO_QUEUE_CONFIG);
crate::wdf_size_const!(WDF_FILEOBJECT_CONFIG_SIZE, WDF_FILEOBJECT_CONFIG);

// 常量或全局状态 PENDING_READ_QUEUE：保存对应的系统资源或同步对象句柄。
static PENDING_READ_QUEUE: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

// 函数 create：创建并配置对应对象或设备资源。
pub unsafe fn create(driver: WDFDRIVER, registry_path: PCUNICODE_STRING) -> NTSTATUS {
    // 局部变量 sddl_text：保存名称、路径或文本配置值。
    let sddl_text = wide_null("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;AU)");
    // 局部变量 sddl：保存当前处理步骤所需的中间值。
    let mut sddl = unicode_string(&sddl_text);

    // SAFETY: Driver is live and SDDL is a valid counted string.
    // 局部变量 device_init：保存当前处理步骤所需的中间值。
    let mut device_init = unsafe {
        call_unsafe_wdf_function_binding!(WdfControlDeviceInitAllocate, driver, &mut sddl)
    };
    if device_init.is_null() {
        record_init_status(registry_path, 31, wdk_sys::STATUS_INSUFFICIENT_RESOURCES);
        return wdk_sys::STATUS_INSUFFICIENT_RESOURCES;
    }

    // 局部变量 device_name_text：保存名称、路径或文本配置值。
    let device_name_text = wide_null(r"\Device\com-monitor");
    // 局部变量 device_name：保存名称、路径或文本配置值。
    let mut device_name = unicode_string(&device_name_text);
    // SAFETY: device_init is owned by this function until WdfDeviceCreate.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfDeviceInitAssignName, device_init, &mut device_name,)
    };
    if !nt_success(status) {
        // SAFETY: WdfDeviceCreate has not consumed device_init.
        unsafe { call_unsafe_wdf_function_binding!(WdfDeviceInitFree, device_init) };
        record_init_status(registry_path, 32, status);
        return status;
    }

    // SAFETY: Buffered I/O provides stable system buffers for ReadFile/IOCTLs.
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetIoType,
            device_init,
            _WDF_DEVICE_IO_TYPE::WdfDeviceIoBuffered,
        );
    }

    // 局部变量 file_config：保存当前请求、上下文或配置状态。
    let mut file_config = WDF_FILEOBJECT_CONFIG {
        Size: WDF_FILEOBJECT_CONFIG_SIZE,
        EvtDeviceFileCreate: Some(evt_file_create),
        EvtFileClose: Some(evt_file_close),
        EvtFileCleanup: Some(evt_file_cleanup),
        FileObjectClass: _WDF_FILEOBJECT_CLASS::WdfFileObjectWdfCanUseFsContext,
        ..WDF_FILEOBJECT_CONFIG::default()
    };
    // 局部变量 file_attributes：保存当前处理步骤所需的中间值。
    let mut file_attributes = ObjectAttributes::new(context_type_info!(ClientContext));
    // SAFETY: Both configurations remain valid for the call.
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetFileObjectConfig,
            device_init,
            &mut file_config,
            file_attributes.as_wdf(),
        );
    }

    // 局部变量 device：保存对应的系统资源或同步对象句柄。
    let mut device: WDFDEVICE = null_mut();
    // SAFETY: WdfDeviceCreate consumes the initialized pointer on success.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceCreate,
            &mut device_init,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut device,
        )
    };
    if !nt_success(status) {
        record_init_status(registry_path, 33, status);
        return status;
    }

    // 局部变量 link_text：保存名称、路径或文本配置值。
    let link_text = wide_null(r"\DosDevices\com-monitor");
    // 局部变量 link：保存当前处理步骤所需的中间值。
    let mut link = unicode_string(&link_text);
    // SAFETY: The named control device is live.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfDeviceCreateSymbolicLink, device, &mut link)
    };
    if !nt_success(status) {
        record_init_status(registry_path, 34, status);
        return status;
    }

    // SAFETY: Queue creation uses the live control device.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe { create_queues(device) };
    if !nt_success(status) {
        record_init_status(registry_path, 35, status);
        return status;
    }

    // SAFETY: All control-device initialization is complete.
    unsafe { call_unsafe_wdf_function_binding!(WdfControlFinishInitializing, device) };
    println!("[com-monitor] control device \\\\.\\com-monitor ready");
    STATUS_SUCCESS
}

// 函数 create_queues：创建并配置对应对象或设备资源。
unsafe fn create_queues(device: WDFDEVICE) -> NTSTATUS {
    // 局部变量 default_config：保存当前请求、上下文或配置状态。
    let mut default_config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchParallel,
        PowerManaged: _WDF_TRI_STATE::WdfFalse,
        DefaultQueue: 1,
        EvtIoRead: Some(evt_control_read),
        EvtIoDeviceControl: Some(evt_control_ioctl),
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    default_config.Settings.Parallel.NumberOfPresentedRequests = u32::MAX;
    // 局部变量 default_queue：保存对应的系统资源或同步对象句柄。
    let mut default_queue: WDFQUEUE = null_mut();
    // SAFETY: Configuration and output pointers are valid.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut default_config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut default_queue,
        )
    };
    if !nt_success(status) {
        return status;
    }

    // 局部变量 pending_config：保存当前请求、上下文或配置状态。
    let mut pending_config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchManual,
        PowerManaged: _WDF_TRI_STATE::WdfFalse,
        EvtIoCanceledOnQueue: Some(evt_pending_read_cancelled),
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    // 局部变量 pending_queue：保存对应的系统资源或同步对象句柄。
    let mut pending_queue: WDFQUEUE = null_mut();
    // SAFETY: Configuration and output pointers are valid.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut pending_config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut pending_queue,
        )
    };
    if nt_success(status) {
        PENDING_READ_QUEUE.store(pending_queue.cast(), Ordering::Release);
    }
    status
}

// 函数 evt_file_create：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_file_create(_device: WDFDEVICE, request: WDFREQUEST, file_object: WDFFILEOBJECT) {
    // SAFETY: The file object was created with ClientContext attributes.
    unsafe {
        // 局部变量 client：保存当前处理步骤所需的中间值。
        let client = get_client_context(file_object as WDFOBJECT);
        (*client).cursor = EVENT_RING.next_sequence();
    }
    complete_request(request, STATUS_SUCCESS, 0);
}

// 函数 evt_file_close：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_file_close(_file_object: WDFFILEOBJECT) {}

// 函数 evt_file_cleanup：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_file_cleanup(file_object: WDFFILEOBJECT) {
    // Remove only reads belonging to the closing handle.
    unsafe {
        // 局部变量 pending_queue：保存对应的系统资源或同步对象句柄。
        let pending_queue = pending_read_queue();
        if pending_queue.is_null() {
            return;
        }
        loop {
            // 局部变量 request：保存当前请求、上下文或配置状态。
            let mut request: WDFREQUEST = null_mut();
            // 局部变量 status：保存操作返回的状态码或结果。
            let status = call_unsafe_wdf_function_binding!(
                WdfIoQueueRetrieveRequestByFileObject,
                pending_queue,
                file_object,
                &mut request,
            );
            if !nt_success(status) {
                break;
            }
            complete_request(request, STATUS_CANCELLED, 0);
        }
    }
}

// 函数 evt_pending_read_cancelled：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_pending_read_cancelled(_queue: WDFQUEUE, request: WDFREQUEST) {
    complete_request(request, STATUS_CANCELLED, 0);
}

// 函数 evt_control_read：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_control_read(_queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    unsafe {
        match try_complete_read(request, length) {
            STATUS_NO_MORE_ENTRIES => {
                // 局部变量 pending_queue：保存对应的系统资源或同步对象句柄。
                let pending_queue = pending_read_queue();
                if pending_queue.is_null() {
                    complete_request(request, STATUS_INVALID_DEVICE_REQUEST, 0);
                    return;
                }
                // 局部变量 status：保存操作返回的状态码或结果。
                let status = call_unsafe_wdf_function_binding!(
                    WdfRequestForwardToIoQueue,
                    request,
                    pending_queue,
                );
                if !nt_success(status) {
                    complete_request(request, status, 0);
                    return;
                }
                // Close the race between the initial empty check and enqueue.
                complete_pending_reads();
            }
            status if !nt_success(status) => complete_request(request, status, 0),
            _ => {}
        }
    }
}

// 函数 evt_control_ioctl：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_control_ioctl(
    _queue: WDFQUEUE,
    request: WDFREQUEST,
    output_size: usize,
    input_size: usize,
    ioctl: u32,
) {
    unsafe {
        match ioctl {
            IOCTL_ADD_PORT => ioctl_change_port(request, input_size, true),
            IOCTL_REMOVE_PORT => ioctl_change_port(request, input_size, false),
            IOCTL_QUERY_PORTS => ioctl_query_ports(request, output_size),
            _ => complete_request(request, STATUS_INVALID_DEVICE_REQUEST, 0),
        }
    }
}

// 函数 ioctl_change_port：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn ioctl_change_port(request: WDFREQUEST, input_size: usize, add: bool) {
    if input_size < size_of::<PortName>() {
        complete_request(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    // 局部变量 input：保存当前处理的二进制数据或缓冲区。
    let mut input: PVOID = null_mut();
    // SAFETY: The framework validates and returns the buffered input.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveInputBuffer,
            request,
            size_of::<PortName>(),
            &mut input,
            null_mut(),
        )
    };
    if !nt_success(status) {
        complete_request(request, status, 0);
        return;
    }
    // SAFETY: Input was validated for one PortName.
    // 局部变量 port：保存当前对象的编号、位置或唯一标识。
    let port = unsafe { &*input.cast::<PortName>() };
    // 局部变量 index：保存当前对象的编号、位置或唯一标识。
    let Some(index) = parse_port_index(&port.name) else {
        complete_request(request, STATUS_INVALID_PARAMETER, 0);
        return;
    };

    // 局部变量 status：保存操作返回的状态码或结果。
    let status = if add {
        // SAFETY: Ring initialization completed before control creation.
        unsafe { EVENT_RING.add_port(index) }
    } else {
        // SAFETY: Ring initialization completed before control creation.
        unsafe { EVENT_RING.remove_port(index) }
    };
    complete_request(request, status, 0);
}

// 函数 ioctl_query_ports：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn ioctl_query_ports(request: WDFREQUEST, output_size: usize) {
    if output_size < size_of::<PortList>() {
        complete_request(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    // 局部变量 output：保存当前处理的二进制数据或缓冲区。
    let output = match unsafe { request_output_buffer(request, size_of::<PortList>()) } {
        Ok(output) => output,
        Err(status) => {
            complete_request(request, status, 0);
            return;
        }
    };
    // 局部变量 list：保存当前处理步骤所需的中间值。
    let list = output.cast::<PortList>();
    // SAFETY: KMDF returned a writable buffered-I/O region of at least one
    // PortList. Initialize it in place so the 17 KiB structure is never
    // materialized on the small kernel stack.
    unsafe {
        list.cast::<u8>().write_bytes(0, size_of::<PortList>());
        EVENT_RING.query_ports(&mut *list);
    }
    complete_request(request, STATUS_SUCCESS, size_of::<PortList>());
}

// 函数 request_output_buffer：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn request_output_buffer(request: WDFREQUEST, minimum: usize) -> Result<*mut u8, NTSTATUS> {
    // SAFETY: The callback owns a live request for the duration of this call.
    unsafe { Request::from_raw(request) }.output(minimum)
}

// 函数 try_complete_read：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn try_complete_read(request: WDFREQUEST, output_size: usize) -> NTSTATUS {
    if output_size < size_of::<EventHeader>() {
        return STATUS_BUFFER_TOO_SMALL;
    }
    // 局部变量 output：保存当前处理的二进制数据或缓冲区。
    let output = match unsafe { request_output_buffer(request, size_of::<EventHeader>()) } {
        Ok(output) => output,
        Err(status) => return status,
    };
    // SAFETY: A control read is always associated with a framework file object.
    // 局部变量 file_object：保存当前处理步骤所需的中间值。
    let file_object =
        unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetFileObject, request) };
    if file_object.is_null() {
        return STATUS_INVALID_DEVICE_REQUEST;
    }
    // SAFETY: The file object was created with ClientContext.
    // 局部变量 client：保存当前处理步骤所需的中间值。
    let client = unsafe { get_client_context(file_object as WDFOBJECT) };
    // 局部变量 written：保存当前处理步骤所需的中间值。
    let mut written = 0usize;
    // SAFETY: Output is a nonpaged buffered-I/O system buffer.
    // 局部变量 status：保存操作返回的状态码或结果。
    let status =
        unsafe { EVENT_RING.copy_since(&mut (*client).cursor, output, output_size, &mut written) };
    if nt_success(status) {
        complete_request(request, STATUS_SUCCESS, written);
    }
    status
}

// 函数 complete_pending_reads：完成挂起操作并回传状态和结果长度。
pub unsafe fn complete_pending_reads() {
    // 局部变量 queue：保存对应的系统资源或同步对象句柄。
    let queue = pending_read_queue();
    if queue.is_null() {
        return;
    }

    // 局部变量 queued：保存当前处理步骤所需的中间值。
    let mut queued = 0u32;
    // SAFETY: Queue is live while the control device exists.
    unsafe {
        // 局部变量 _：保存当前处理步骤所需的中间值。
        let _ =
            call_unsafe_wdf_function_binding!(WdfIoQueueGetState, queue, &mut queued, null_mut(),);
    }
    for _ in 0..queued {
        // 局部变量 request：保存当前请求、上下文或配置状态。
        let mut request: WDFREQUEST = null_mut();
        // SAFETY: Manual queue retrieval transfers ownership on success.
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe {
            call_unsafe_wdf_function_binding!(WdfIoQueueRetrieveNextRequest, queue, &mut request,)
        };
        if !nt_success(status) {
            break;
        }

        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        let mut output: PVOID = null_mut();
        // 局部变量 length：保存长度、数量或容量限制。
        let mut length = 0usize;
        // SAFETY: This only queries the buffered output length.
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfRequestRetrieveOutputBuffer,
                request,
                size_of::<EventHeader>(),
                &mut output,
                &mut length,
            )
        };
        if !nt_success(status) {
            complete_request(request, status, 0);
            continue;
        }

        // SAFETY: Request ownership is held by this function.
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe { try_complete_read(request, length) };
        if status == STATUS_NO_MORE_ENTRIES {
            // SAFETY: Return the still-owned request to the manual queue.
            // 局部变量 requeue：保存对应的系统资源或同步对象句柄。
            let requeue = unsafe {
                call_unsafe_wdf_function_binding!(WdfRequestForwardToIoQueue, request, queue,)
            };
            if !nt_success(requeue) {
                complete_request(request, requeue, 0);
            }
        } else if !nt_success(status) {
            complete_request(request, status, 0);
        }
    }
}

// 函数 pending_read_queue：封装对应处理步骤，并集中管理其状态与错误边界。
fn pending_read_queue() -> WDFQUEUE {
    PENDING_READ_QUEUE.load(Ordering::Acquire).cast()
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

// 函数 unicode_string：封装对应处理步骤，并集中管理其状态与错误边界。
fn unicode_string(buffer: &[u16]) -> UNICODE_STRING {
    // 局部变量 chars：保存当前处理步骤所需的中间值。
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
