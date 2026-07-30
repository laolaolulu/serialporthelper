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
use crate::wdf_compat::ObjectAttributes;
use crate::wdf_context::context_type_info;
use crate::{complete_request, get_client_context, record_init_status};
use com_abi::monitor::{
    ABI_VERSION, EventHeader, IOCTL_ADD_PORT, IOCTL_GET_VERSION, IOCTL_QUERY_PORTS,
    IOCTL_REMOVE_PORT, MAX_MONITORED_PORTS, MAX_PAYLOAD, PortList, PortName, Version,
    parse_port_index,
};

crate::wdf_size_const!(WDF_IO_QUEUE_CONFIG_SIZE, WDF_IO_QUEUE_CONFIG);
crate::wdf_size_const!(WDF_FILEOBJECT_CONFIG_SIZE, WDF_FILEOBJECT_CONFIG);

static PENDING_READ_QUEUE: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

pub unsafe fn create(driver: WDFDRIVER, registry_path: PCUNICODE_STRING) -> NTSTATUS {
    let sddl_text = wide_null("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;AU)");
    let mut sddl = unicode_string(&sddl_text);

    // SAFETY: Driver is live and SDDL is a valid counted string.
    let mut device_init = unsafe {
        call_unsafe_wdf_function_binding!(WdfControlDeviceInitAllocate, driver, &mut sddl)
    };
    if device_init.is_null() {
        record_init_status(registry_path, 31, wdk_sys::STATUS_INSUFFICIENT_RESOURCES);
        return wdk_sys::STATUS_INSUFFICIENT_RESOURCES;
    }

    let device_name_text = wide_null(r"\Device\com-monitor");
    let mut device_name = unicode_string(&device_name_text);
    // SAFETY: device_init is owned by this function until WdfDeviceCreate.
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

    let mut file_config = WDF_FILEOBJECT_CONFIG {
        Size: WDF_FILEOBJECT_CONFIG_SIZE,
        EvtDeviceFileCreate: Some(evt_file_create),
        EvtFileClose: Some(evt_file_close),
        EvtFileCleanup: Some(evt_file_cleanup),
        FileObjectClass: _WDF_FILEOBJECT_CLASS::WdfFileObjectWdfCanUseFsContext,
        ..WDF_FILEOBJECT_CONFIG::default()
    };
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

    let mut device: WDFDEVICE = null_mut();
    // SAFETY: WdfDeviceCreate consumes the initialized pointer on success.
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

    let link_text = wide_null(r"\DosDevices\com-monitor");
    let mut link = unicode_string(&link_text);
    // SAFETY: The named control device is live.
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfDeviceCreateSymbolicLink, device, &mut link)
    };
    if !nt_success(status) {
        record_init_status(registry_path, 34, status);
        return status;
    }

    // SAFETY: Queue creation uses the live control device.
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

unsafe fn create_queues(device: WDFDEVICE) -> NTSTATUS {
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
    let mut default_queue: WDFQUEUE = null_mut();
    // SAFETY: Configuration and output pointers are valid.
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

    let mut pending_config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchManual,
        PowerManaged: _WDF_TRI_STATE::WdfFalse,
        EvtIoCanceledOnQueue: Some(evt_pending_read_cancelled),
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    let mut pending_queue: WDFQUEUE = null_mut();
    // SAFETY: Configuration and output pointers are valid.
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

extern "C" fn evt_file_create(_device: WDFDEVICE, request: WDFREQUEST, file_object: WDFFILEOBJECT) {
    // SAFETY: The file object was created with ClientContext attributes.
    unsafe {
        let client = get_client_context(file_object as WDFOBJECT);
        (*client).cursor = EVENT_RING.next_sequence();
    }
    complete_request(request, STATUS_SUCCESS, 0);
}

extern "C" fn evt_file_close(_file_object: WDFFILEOBJECT) {}

extern "C" fn evt_file_cleanup(file_object: WDFFILEOBJECT) {
    // Remove only reads belonging to the closing handle.
    unsafe {
        let pending_queue = pending_read_queue();
        if pending_queue.is_null() {
            return;
        }
        loop {
            let mut request: WDFREQUEST = null_mut();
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

extern "C" fn evt_pending_read_cancelled(_queue: WDFQUEUE, request: WDFREQUEST) {
    complete_request(request, STATUS_CANCELLED, 0);
}

extern "C" fn evt_control_read(_queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    unsafe {
        match try_complete_read(request, length) {
            STATUS_NO_MORE_ENTRIES => {
                let pending_queue = pending_read_queue();
                if pending_queue.is_null() {
                    complete_request(request, STATUS_INVALID_DEVICE_REQUEST, 0);
                    return;
                }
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

extern "C" fn evt_control_ioctl(
    _queue: WDFQUEUE,
    request: WDFREQUEST,
    output_size: usize,
    input_size: usize,
    ioctl: u32,
) {
    unsafe {
        match ioctl {
            IOCTL_GET_VERSION => ioctl_get_version(request, output_size),
            IOCTL_ADD_PORT => ioctl_change_port(request, input_size, true),
            IOCTL_REMOVE_PORT => ioctl_change_port(request, input_size, false),
            IOCTL_QUERY_PORTS => ioctl_query_ports(request, output_size),
            _ => complete_request(request, STATUS_INVALID_DEVICE_REQUEST, 0),
        }
    }
}

unsafe fn ioctl_get_version(request: WDFREQUEST, output_size: usize) {
    if output_size < size_of::<Version>() {
        complete_request(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    let output = match unsafe { request_output_buffer(request, size_of::<Version>()) } {
        Ok(output) => output,
        Err(status) => {
            complete_request(request, status, 0);
            return;
        }
    };
    let version = Version {
        abi_version: ABI_VERSION,
        event_header_size: EventHeader::size(),
        max_payload: MAX_PAYLOAD as u32,
        max_monitored_ports: MAX_MONITORED_PORTS as u32,
    };
    // SAFETY: Output was validated for one Version.
    unsafe { output.cast::<Version>().write(version) };
    complete_request(request, STATUS_SUCCESS, size_of::<Version>());
}

unsafe fn ioctl_change_port(request: WDFREQUEST, input_size: usize, add: bool) {
    if input_size < size_of::<PortName>() {
        complete_request(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    let mut input: PVOID = null_mut();
    // SAFETY: The framework validates and returns the buffered input.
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
    let port = unsafe { &*input.cast::<PortName>() };
    let Some(index) = parse_port_index(&port.name) else {
        complete_request(request, STATUS_INVALID_PARAMETER, 0);
        return;
    };

    let status = if add {
        // SAFETY: Ring initialization completed before control creation.
        unsafe { EVENT_RING.add_port(index) }
    } else {
        // SAFETY: Ring initialization completed before control creation.
        unsafe { EVENT_RING.remove_port(index) }
    };
    complete_request(request, status, 0);
}

unsafe fn ioctl_query_ports(request: WDFREQUEST, output_size: usize) {
    if output_size < size_of::<PortList>() {
        complete_request(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    let output = match unsafe { request_output_buffer(request, size_of::<PortList>()) } {
        Ok(output) => output,
        Err(status) => {
            complete_request(request, status, 0);
            return;
        }
    };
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

unsafe fn request_output_buffer(request: WDFREQUEST, minimum: usize) -> Result<*mut u8, NTSTATUS> {
    let mut output: PVOID = null_mut();
    // SAFETY: The framework validates the output buffer.
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveOutputBuffer,
            request,
            minimum,
            &mut output,
            null_mut(),
        )
    };
    if nt_success(status) {
        Ok(output.cast())
    } else {
        Err(status)
    }
}

unsafe fn try_complete_read(request: WDFREQUEST, output_size: usize) -> NTSTATUS {
    if output_size < size_of::<EventHeader>() {
        return STATUS_BUFFER_TOO_SMALL;
    }
    let output = match unsafe { request_output_buffer(request, size_of::<EventHeader>()) } {
        Ok(output) => output,
        Err(status) => return status,
    };
    // SAFETY: A control read is always associated with a framework file object.
    let file_object =
        unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetFileObject, request) };
    if file_object.is_null() {
        return STATUS_INVALID_DEVICE_REQUEST;
    }
    // SAFETY: The file object was created with ClientContext.
    let client = unsafe { get_client_context(file_object as WDFOBJECT) };
    let mut written = 0usize;
    // SAFETY: Output is a nonpaged buffered-I/O system buffer.
    let status =
        unsafe { EVENT_RING.copy_since(&mut (*client).cursor, output, output_size, &mut written) };
    if nt_success(status) {
        complete_request(request, STATUS_SUCCESS, written);
    }
    status
}

pub unsafe fn complete_pending_reads() {
    let queue = pending_read_queue();
    if queue.is_null() {
        return;
    }

    let mut queued = 0u32;
    // SAFETY: Queue is live while the control device exists.
    unsafe {
        let _ =
            call_unsafe_wdf_function_binding!(WdfIoQueueGetState, queue, &mut queued, null_mut(),);
    }
    for _ in 0..queued {
        let mut request: WDFREQUEST = null_mut();
        // SAFETY: Manual queue retrieval transfers ownership on success.
        let status = unsafe {
            call_unsafe_wdf_function_binding!(WdfIoQueueRetrieveNextRequest, queue, &mut request,)
        };
        if !nt_success(status) {
            break;
        }

        let mut output: PVOID = null_mut();
        let mut length = 0usize;
        // SAFETY: This only queries the buffered output length.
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
        let status = unsafe { try_complete_read(request, length) };
        if status == STATUS_NO_MORE_ENTRIES {
            // SAFETY: Return the still-owned request to the manual queue.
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

fn pending_read_queue() -> WDFQUEUE {
    PENDING_READ_QUEUE.load(Ordering::Acquire).cast()
}

fn wide_null(value: &str) -> [u16; 64] {
    let mut output = [0u16; 64];
    for (index, ch) in value.encode_utf16().take(output.len() - 1).enumerate() {
        output[index] = ch;
    }
    output
}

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
