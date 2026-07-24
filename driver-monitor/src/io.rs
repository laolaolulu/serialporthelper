//! Serial data interception and transparent request forwarding.

use core::cmp::min;
use core::ptr::null_mut;
use core::sync::atomic::Ordering;

use wdk::nt_success;
use wdk_sys::{
    _WDF_IO_QUEUE_DISPATCH_TYPE, _WDF_TRI_STATE, NTSTATUS, PVOID, STATUS_SUCCESS,
    WDF_IO_QUEUE_CONFIG, WDF_NO_OBJECT_ATTRIBUTES, WDF_REQUEST_COMPLETION_PARAMS, WDFDEVICE,
    WDFIOTARGET, WDFOBJECT, WDFQUEUE, WDFREQUEST, call_unsafe_wdf_function_binding,
};

use crate::abi::{Direction, MAX_PAYLOAD};
use crate::ring::EVENT_RING;
use crate::{complete_request, get_filter_device_context, get_request_context};

crate::wdf_size_const!(WDF_IO_QUEUE_CONFIG_SIZE, WDF_IO_QUEUE_CONFIG);

pub(crate) fn create_filter_queue(device: WDFDEVICE) -> NTSTATUS {
    let mut config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchParallel,
        PowerManaged: _WDF_TRI_STATE::WdfUseDefault,
        DefaultQueue: 1,
        EvtIoRead: Some(evt_io_read),
        EvtIoWrite: Some(evt_io_write),
        EvtIoDeviceControl: Some(evt_io_device_control),
        EvtIoInternalDeviceControl: Some(evt_io_internal_device_control),
        EvtIoDefault: Some(evt_io_default),
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    config.Settings.Parallel.NumberOfPresentedRequests = u32::MAX;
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

extern "C" fn evt_io_read(queue: WDFQUEUE, request: WDFREQUEST, _length: usize) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        let port = device_port_index(device);
        if port != 0 && EVENT_RING.is_monitored(port) {
            let request_context = get_request_context(request as WDFOBJECT);
            (*request_context).process_id = current_process_id();
            forward_with_read_completion(device, request);
        } else {
            forward_request(device, request);
        }
    }
}

extern "C" fn evt_io_write(queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        capture_write(device, request, length);
        forward_request(device, request);
    }
}

extern "C" fn evt_io_device_control(
    queue: WDFQUEUE,
    request: WDFREQUEST,
    _output_size: usize,
    _input_size: usize,
    _ioctl: u32,
) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        forward_request(device, request);
    }
}

extern "C" fn evt_io_internal_device_control(
    queue: WDFQUEUE,
    request: WDFREQUEST,
    _output_size: usize,
    _input_size: usize,
    _ioctl: u32,
) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        forward_request(device, request);
    }
}

extern "C" fn evt_io_default(queue: WDFQUEUE, request: WDFREQUEST) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        forward_request(device, request);
    }
}

unsafe fn capture_write(device: WDFDEVICE, request: WDFREQUEST, length: usize) {
    let port = unsafe { device_port_index(device) };
    if port == 0 || !(unsafe { EVENT_RING.is_monitored(port) }) {
        return;
    }
    if length == 0 {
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

    let capture_size = min(length, MAX_PAYLOAD);
    let mut buffer: PVOID = null_mut();
    // SAFETY: The request is owned here and capture_size does not exceed it.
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

unsafe extern "C" fn read_completion(
    request: WDFREQUEST,
    _target: WDFIOTARGET,
    _parameters: *mut WDF_REQUEST_COMPLETION_PARAMS,
    context: PVOID,
) {
    let device = context.cast();
    // SAFETY: The completion context is the live parent device handle.
    let port = unsafe { device_port_index(device) };
    // SAFETY: Request remains valid until this routine completes it.
    let status = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetStatus, request) };
    // SAFETY: Information is valid after lower-target completion.
    let information =
        unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetInformation, request) as usize };

    if nt_success(status)
        && information != 0
        && port != 0
        && unsafe { EVENT_RING.is_monitored(port) }
    {
        let capture_size = min(information, MAX_PAYLOAD);
        let mut buffer: PVOID = null_mut();
        // SAFETY: Lower driver completed successfully with `information` bytes.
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
            let request_context = unsafe { get_request_context(request as WDFOBJECT) };
            let process_id = unsafe { (*request_context).process_id };
            // SAFETY: Output buffer remains valid during completion.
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
    let target = unsafe { call_unsafe_wdf_function_binding!(WdfDeviceGetIoTarget, device) };
    // SAFETY: Request was formatted and completion is installed.
    let sent =
        unsafe { call_unsafe_wdf_function_binding!(WdfRequestSend, request, target, null_mut()) };
    if sent == 0 {
        // SAFETY: Failed send leaves ownership with this driver.
        let status = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetStatus, request) };
        complete_request(request, status, 0);
    }
}

unsafe fn forward_request(device: WDFDEVICE, request: WDFREQUEST) {
    // SAFETY: Request is owned by this queue callback.
    unsafe {
        call_unsafe_wdf_function_binding!(WdfRequestFormatRequestUsingCurrentType, request);
    }
    // SAFETY: The default I/O target is the next-lower stack device.
    let target = unsafe { call_unsafe_wdf_function_binding!(WdfDeviceGetIoTarget, device) };
    // SAFETY: Null send options select normal asynchronous forwarding.
    let sent =
        unsafe { call_unsafe_wdf_function_binding!(WdfRequestSend, request, target, null_mut()) };
    if sent == 0 {
        // SAFETY: Failed send leaves ownership with this driver.
        let status = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetStatus, request) };
        complete_request(request, status, 0);
    }
}

unsafe fn device_port_index(device: WDFDEVICE) -> u16 {
    // SAFETY: Filter devices are created with FilterDeviceContext.
    let context = unsafe { get_filter_device_context(device as WDFOBJECT) };
    // SAFETY: Context remains live with its device.
    unsafe { (*context).port_index.load(Ordering::Acquire) }
}

fn current_process_id() -> u32 {
    // SAFETY: Kernel routine returns the current process identifier.
    unsafe { PsGetCurrentProcessId() as usize as u32 }
}

unsafe extern "system" {
    fn PsGetCurrentProcessId() -> *mut core::ffi::c_void;
}
