use core::mem::size_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

use com_abi::virtual_port::{
    ABI_VERSION, AddPortRequest, AddPortResult, FrameHeader, IOCTL_ADD_PORT,
    IOCTL_CLAIM_DATA_CHANNEL, IOCTL_GET_VERSION, IOCTL_QUERY_PORTS, IOCTL_REMOVE_PORT,
    MAX_FRAME_PAYLOAD, MAX_PORTS, OUTBOUND_SLOT_COUNT, PORT_RX_CAPACITY, PortList, PortState,
    RemovePortRequest, Version,
};
use wdk::nt_success;
use wdk_sys::{
    _WDF_DEVICE_IO_TYPE, _WDF_EXECUTION_LEVEL, _WDF_FILEOBJECT_CLASS, _WDF_IO_QUEUE_DISPATCH_TYPE,
    _WDF_TRI_STATE, NTSTATUS, PVOID, STATUS_BUFFER_TOO_SMALL, STATUS_CANCELLED,
    STATUS_INVALID_DEVICE_REQUEST, STATUS_INVALID_PARAMETER, STATUS_NO_MORE_ENTRIES,
    STATUS_SHARING_VIOLATION, STATUS_SUCCESS, UNICODE_STRING, WDF_FILEOBJECT_CONFIG,
    WDF_IO_QUEUE_CONFIG, WDF_NO_OBJECT_ATTRIBUTES, WDF_TIMER_CONFIG, WDFDEVICE, WDFDRIVER,
    WDFFILEOBJECT, WDFOBJECT, WDFQUEUE, WDFREQUEST, WDFTIMER, call_unsafe_wdf_function_binding,
};

use crate::child::ChildIdentification;
use crate::wdf_compat::ObjectAttributes;
use crate::{complete, get_child_context};

const WDF_IO_QUEUE_CONFIG_SIZE: u32 = size_of::<WDF_IO_QUEUE_CONFIG>() as u32;
const WDF_FILEOBJECT_CONFIG_SIZE: u32 = size_of::<WDF_FILEOBJECT_CONFIG>() as u32;
const WDF_TIMER_CONFIG_SIZE: u32 = size_of::<WDF_TIMER_CONFIG>() as u32;
const ADD_READY_POLL_MS: u32 = 100;
const ADD_READY_MAX_POLLS: u16 = 100;
const STATUS_IO_TIMEOUT: NTSTATUS = 0xC000_00B5u32 as NTSTATUS;

static DATA_OWNER: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());
static PENDING_CONTROL_READS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());
static PENDING_CONTROL_WRITES: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

pub unsafe fn create(driver: WDFDRIVER) -> NTSTATUS {
    let sddl_buffer = wide_null("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;AU)");
    let mut sddl = unicode_string(&sddl_buffer);
    let mut init = unsafe {
        call_unsafe_wdf_function_binding!(WdfControlDeviceInitAllocate, driver, &mut sddl)
    };
    if init.is_null() {
        return wdk_sys::STATUS_INSUFFICIENT_RESOURCES;
    }
    let name_buffer = wide_null(r"\Device\com-virtual");
    let mut name = unicode_string(&name_buffer);
    let status =
        unsafe { call_unsafe_wdf_function_binding!(WdfDeviceInitAssignName, init, &mut name) };
    if !nt_success(status) {
        unsafe { call_unsafe_wdf_function_binding!(WdfDeviceInitFree, init) };
        return status;
    }
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetIoType,
            init,
            _WDF_DEVICE_IO_TYPE::WdfDeviceIoBuffered,
        );
    }
    let mut request_attributes = ObjectAttributes::new(crate::wdf_context::context_type_info!(
        ControlRequestContext
    ));
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetRequestAttributes,
            init,
            request_attributes.as_wdf(),
        );
    }
    let mut file_config = WDF_FILEOBJECT_CONFIG {
        Size: WDF_FILEOBJECT_CONFIG_SIZE,
        EvtDeviceFileCreate: Some(evt_file_create),
        EvtFileClose: Some(evt_file_close),
        EvtFileCleanup: Some(evt_file_cleanup),
        FileObjectClass: _WDF_FILEOBJECT_CLASS::WdfFileObjectWdfCannotUseFsContexts,
        AutoForwardCleanupClose: 0,
    };
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetFileObjectConfig,
            init,
            &mut file_config,
            WDF_NO_OBJECT_ATTRIBUTES,
        );
    }
    let mut attributes = ObjectAttributes::new(null_mut());
    attributes.execution_level = _WDF_EXECUTION_LEVEL::WdfExecutionLevelPassive;
    let mut device: WDFDEVICE = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceCreate,
            &mut init,
            attributes.as_wdf(),
            &mut device,
        )
    };
    if !nt_success(status) {
        return status;
    }
    let link_buffer = wide_null(r"\DosDevices\com-virtual");
    let mut link = unicode_string(&link_buffer);
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfDeviceCreateSymbolicLink, device, &mut link)
    };
    if !nt_success(status) {
        return status;
    }

    let mut pending_config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchManual,
        PowerManaged: _WDF_TRI_STATE::WdfFalse,
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    let mut pending: WDFQUEUE = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut pending_config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut pending,
        )
    };
    if !nt_success(status) {
        return status;
    }
    PENDING_CONTROL_READS.store(pending.cast(), Ordering::Release);
    let mut pending_write_config = pending_config;
    let mut pending_writes: WDFQUEUE = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut pending_write_config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut pending_writes,
        )
    };
    if !nt_success(status) {
        return status;
    }
    PENDING_CONTROL_WRITES.store(pending_writes.cast(), Ordering::Release);

    let mut queue_config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchParallel,
        PowerManaged: _WDF_TRI_STATE::WdfFalse,
        DefaultQueue: 1,
        EvtIoRead: Some(evt_read),
        EvtIoWrite: Some(evt_write),
        EvtIoDeviceControl: Some(evt_ioctl),
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    queue_config.Settings.Parallel.NumberOfPresentedRequests = u32::MAX;
    let mut queue: WDFQUEUE = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut queue_config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut queue,
        )
    };
    if !nt_success(status) {
        return status;
    }
    unsafe { call_unsafe_wdf_function_binding!(WdfControlFinishInitializing, device) };
    STATUS_SUCCESS
}

extern "C" fn evt_file_create(_device: WDFDEVICE, request: WDFREQUEST, _file: WDFFILEOBJECT) {
    complete(request, STATUS_SUCCESS, 0);
}

extern "C" fn evt_file_cleanup(file: WDFFILEOBJECT) {
    let owner = DATA_OWNER.load(Ordering::Acquire);
    if owner == file.cast() {
        let _ = DATA_OWNER.compare_exchange(owner, null_mut(), Ordering::AcqRel, Ordering::Acquire);
    }
    for pending in [&PENDING_CONTROL_READS, &PENDING_CONTROL_WRITES] {
        let queue: WDFQUEUE = pending.load(Ordering::Acquire).cast();
        if !queue.is_null() {
            loop {
                let mut request: WDFREQUEST = null_mut();
                let status = unsafe {
                    call_unsafe_wdf_function_binding!(
                        WdfIoQueueRetrieveRequestByFileObject,
                        queue,
                        file,
                        &mut request,
                    )
                };
                if !nt_success(status) {
                    break;
                }
                complete(request, STATUS_CANCELLED, 0);
            }
        }
    }
}

extern "C" fn evt_file_close(_file: WDFFILEOBJECT) {}

extern "C" fn evt_read(_queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    if !request_is_owner(request) {
        complete(request, STATUS_INVALID_DEVICE_REQUEST, 0);
        return;
    }
    unsafe {
        match try_complete_read(request, length) {
            STATUS_NO_MORE_ENTRIES => {
                let queue: WDFQUEUE = PENDING_CONTROL_READS.load(Ordering::Acquire).cast();
                let status =
                    call_unsafe_wdf_function_binding!(WdfRequestForwardToIoQueue, request, queue);
                if !nt_success(status) {
                    complete(request, status, 0);
                }
            }
            status if !nt_success(status) => complete(request, status, 0),
            _ => {}
        }
    }
}

extern "C" fn evt_write(_queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    if !request_is_owner(request) {
        complete(request, STATUS_INVALID_DEVICE_REQUEST, 0);
        return;
    }
    if length < size_of::<FrameHeader>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    unsafe {
        let mut input: PVOID = null_mut();
        let status = call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveInputBuffer,
            request,
            size_of::<FrameHeader>(),
            &mut input,
            null_mut(),
        );
        if !nt_success(status) {
            complete(request, status, 0);
            return;
        }
        let header = &*input.cast::<FrameHeader>();
        if !header.validate_for_injection(length) {
            complete(request, STATUS_INVALID_PARAMETER, 0);
            return;
        }
        let Some(child) = crate::registry::PORTS.child(header.port) else {
            complete(request, wdk_sys::STATUS_NOT_FOUND, 0);
            return;
        };
        let payload = input.cast::<u8>().add(size_of::<FrameHeader>());
        let status = crate::child::inject(child, payload, header.payload_size as usize);
        if status == wdk_sys::STATUS_DEVICE_BUSY {
            let queue: WDFQUEUE = PENDING_CONTROL_WRITES.load(Ordering::Acquire).cast();
            let status =
                call_unsafe_wdf_function_binding!(WdfRequestForwardToIoQueue, request, queue);
            if !nt_success(status) {
                complete(request, status, 0);
            }
        } else {
            complete(request, status, if nt_success(status) { length } else { 0 });
        }
    }
}

extern "C" fn evt_ioctl(
    _queue: WDFQUEUE,
    request: WDFREQUEST,
    output_size: usize,
    input_size: usize,
    code: u32,
) {
    unsafe {
        match code {
            IOCTL_GET_VERSION => ioctl_get_version(request, output_size),
            IOCTL_CLAIM_DATA_CHANNEL => ioctl_claim(request),
            IOCTL_ADD_PORT => ioctl_add(request, input_size, output_size),
            IOCTL_REMOVE_PORT => ioctl_remove(request, input_size),
            IOCTL_QUERY_PORTS => ioctl_query(request, output_size),
            _ => complete(request, STATUS_INVALID_DEVICE_REQUEST, 0),
        }
    }
}

unsafe fn ioctl_get_version(request: WDFREQUEST, output_size: usize) {
    let version = Version {
        abi_version: ABI_VERSION,
        frame_header_size: FrameHeader::size(),
        max_ports: MAX_PORTS as u32,
        max_frame_payload: MAX_FRAME_PAYLOAD as u32,
        outbound_slot_count: OUTBOUND_SLOT_COUNT as u32,
        port_rx_capacity: PORT_RX_CAPACITY as u32,
    };
    unsafe { write_output(request, output_size, &version) };
}

unsafe fn ioctl_claim(request: WDFREQUEST) {
    let file = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetFileObject, request) };
    if file.is_null() {
        complete(request, STATUS_INVALID_DEVICE_REQUEST, 0);
        return;
    }
    let owner = DATA_OWNER.load(Ordering::Acquire);
    if owner == file.cast()
        || DATA_OWNER
            .compare_exchange(null_mut(), file.cast(), Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        complete(request, STATUS_SUCCESS, 0);
    } else {
        complete(request, STATUS_SHARING_VIOLATION, 0);
    }
}

unsafe fn ioctl_add(request: WDFREQUEST, input_size: usize, output_size: usize) {
    if input_size < size_of::<AddPortRequest>() || output_size < size_of::<AddPortResult>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    let Some(input) = (unsafe { read_input::<AddPortRequest>(request) }) else {
        return;
    };
    let (port, instance_id) = match unsafe { crate::registry::PORTS.reserve(input.requested_port) }
    {
        Ok(value) => value,
        Err(status) => {
            complete(request, status, 0);
            return;
        }
    };
    let mut description = ChildIdentification::new(port, instance_id);
    let list = unsafe { crate::registry::PORTS.child_list() };
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfChildListAddOrUpdateChildDescriptionAsPresent,
            list,
            &mut description.header,
            null_mut(),
        )
    };
    if !nt_success(status) && status != wdk_sys::STATUS_OBJECT_NAME_EXISTS {
        unsafe { crate::registry::PORTS.clear(port, instance_id) };
        complete(request, status, 0);
        return;
    }
    if unsafe { crate::registry::PORTS.state_for_instance(port, instance_id) }
        == PortState::Ready as u8
    {
        unsafe { complete_add(request, output_size, port, instance_id) };
        return;
    }

    let context = unsafe { crate::get_control_request_context(request as WDFOBJECT) };
    unsafe {
        (*context).port = port;
        (*context).polls = 0;
        (*context).instance_id = instance_id;
        (*context).timer = null_mut();
    }
    let mut timer_config = WDF_TIMER_CONFIG {
        Size: WDF_TIMER_CONFIG_SIZE,
        EvtTimerFunc: Some(evt_add_ready_timer),
        Period: ADD_READY_POLL_MS,
        AutomaticSerialization: 0,
        ..WDF_TIMER_CONFIG::default()
    };
    let mut timer_attributes = ObjectAttributes::new(null_mut());
    timer_attributes.parent_object = request as WDFOBJECT;
    let mut timer: WDFTIMER = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfTimerCreate,
            &mut timer_config,
            timer_attributes.as_wdf(),
            &mut timer,
        )
    };
    if !nt_success(status) {
        unsafe { rollback_add(port, instance_id) };
        complete(request, status, 0);
        return;
    }
    unsafe { (*context).timer = timer };
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfRequestMarkCancelableEx, request, Some(evt_add_cancel),)
    };
    if !nt_success(status) {
        unsafe { rollback_add(port, instance_id) };
        complete(request, status, 0);
        return;
    }
    unsafe {
        let _ = call_unsafe_wdf_function_binding!(
            WdfTimerStart,
            timer,
            -((ADD_READY_POLL_MS as i64) * 10_000),
        );
    }
}

unsafe extern "C" fn evt_add_ready_timer(timer: WDFTIMER) {
    let request =
        unsafe { call_unsafe_wdf_function_binding!(WdfTimerGetParentObject, timer) } as WDFREQUEST;
    let context = unsafe { crate::get_control_request_context(request as WDFOBJECT) };
    let port = unsafe { (*context).port };
    let instance_id = unsafe { (*context).instance_id };
    let state = unsafe { crate::registry::PORTS.state_for_instance(port, instance_id) };
    if state == PortState::Ready as u8 {
        let status =
            unsafe { call_unsafe_wdf_function_binding!(WdfRequestUnmarkCancelable, request) };
        if status == STATUS_CANCELLED {
            return;
        }
        unsafe {
            let _ = call_unsafe_wdf_function_binding!(WdfTimerStop, timer, 0);
        }
        unsafe { complete_add(request, size_of::<AddPortResult>(), port, instance_id) };
        return;
    }
    if state == PortState::Empty as u8 || unsafe { (*context).polls } >= ADD_READY_MAX_POLLS {
        let status =
            unsafe { call_unsafe_wdf_function_binding!(WdfRequestUnmarkCancelable, request) };
        if status == STATUS_CANCELLED {
            return;
        }
        unsafe {
            let _ = call_unsafe_wdf_function_binding!(WdfTimerStop, timer, 0);
        }
        unsafe { rollback_add(port, instance_id) };
        complete(
            request,
            if state == PortState::Empty as u8 {
                wdk_sys::STATUS_DEVICE_NOT_READY
            } else {
                STATUS_IO_TIMEOUT
            },
            0,
        );
        return;
    }
    unsafe { (*context).polls += 1 };
}

unsafe extern "C" fn evt_add_cancel(request: WDFREQUEST) {
    let context = unsafe { crate::get_control_request_context(request as WDFOBJECT) };
    let timer = unsafe { (*context).timer };
    if !timer.is_null() {
        unsafe {
            let _ = call_unsafe_wdf_function_binding!(WdfTimerStop, timer, 0);
        }
    }
    unsafe { rollback_add((*context).port, (*context).instance_id) };
    complete(request, STATUS_CANCELLED, 0);
}

unsafe fn complete_add(request: WDFREQUEST, output_size: usize, port: u16, instance_id: u64) {
    let output = AddPortResult {
        assigned_port: port,
        state: PortState::Ready as u8,
        reserved: 0,
        instance_id,
    };
    unsafe { write_output(request, output_size, &output) };
}

unsafe fn rollback_add(port: u16, instance_id: u64) {
    let mut description = ChildIdentification::new(port, instance_id);
    let list = unsafe { crate::registry::PORTS.child_list() };
    if !list.is_null() {
        unsafe {
            let _ = call_unsafe_wdf_function_binding!(
                WdfChildListUpdateChildDescriptionAsMissing,
                list,
                &mut description.header,
            );
        }
    }
    unsafe { crate::registry::PORTS.clear(port, instance_id) };
}

unsafe fn ioctl_remove(request: WDFREQUEST, input_size: usize) {
    if input_size < size_of::<RemovePortRequest>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    let Some(input) = (unsafe { read_input::<RemovePortRequest>(request) }) else {
        return;
    };
    let instance_id = match unsafe { crate::registry::PORTS.begin_remove(input.port) } {
        Ok(value) => value,
        Err(status) => {
            complete(request, status, 0);
            return;
        }
    };
    let mut description = ChildIdentification::new(input.port, instance_id);
    let list = unsafe { crate::registry::PORTS.child_list() };
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfChildListUpdateChildDescriptionAsMissing,
            list,
            &mut description.header,
        )
    };
    if !nt_success(status) {
        complete(request, status, 0);
    } else {
        complete(request, STATUS_SUCCESS, 0);
    }
}

unsafe fn ioctl_query(request: WDFREQUEST, output_size: usize) {
    if output_size < size_of::<PortList>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    let mut output: PVOID = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveOutputBuffer,
            request,
            size_of::<PortList>(),
            &mut output,
            null_mut(),
        )
    };
    if !nt_success(status) {
        complete(request, status, 0);
        return;
    }
    let list = output.cast::<PortList>();
    unsafe {
        list.cast::<u8>().write_bytes(0, size_of::<PortList>());
        crate::registry::PORTS.query(&mut *list);
        for index in 0..(*list).count as usize {
            let entry = &mut (*list).ports[index];
            entry.tx_queued = crate::outbound::OUTBOUND.queued_for_port(entry.port);
            if let Some(child) = crate::registry::PORTS.child(entry.port) {
                let context = get_child_context(child as WDFOBJECT);
                call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*context).rx_lock);
                entry.rx_queued = (*context).rx_count.min(u32::MAX as usize) as u32;
                call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock);
            }
        }
    }
    complete(request, STATUS_SUCCESS, size_of::<PortList>());
}

unsafe fn try_complete_read(request: WDFREQUEST, output_size: usize) -> NTSTATUS {
    let mut output: PVOID = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveOutputBuffer,
            request,
            size_of::<FrameHeader>(),
            &mut output,
            null_mut(),
        )
    };
    if !nt_success(status) {
        return status;
    }
    let mut written = 0usize;
    let status =
        unsafe { crate::outbound::OUTBOUND.pop_into(output.cast(), output_size, &mut written) };
    if nt_success(status) {
        complete(request, STATUS_SUCCESS, written);
        unsafe { crate::child::complete_pending_writes_all() };
        unsafe { crate::child::signal_tx_empty_ports() };
    }
    status
}

pub fn complete_pending_writes() {
    let queue: WDFQUEUE = PENDING_CONTROL_WRITES.load(Ordering::Acquire).cast();
    if queue.is_null() {
        return;
    }
    loop {
        let mut request: WDFREQUEST = null_mut();
        let status = unsafe {
            call_unsafe_wdf_function_binding!(WdfIoQueueRetrieveNextRequest, queue, &mut request)
        };
        if !nt_success(status) {
            break;
        }
        let mut input: PVOID = null_mut();
        let mut length = 0usize;
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfRequestRetrieveInputBuffer,
                request,
                size_of::<FrameHeader>(),
                &mut input,
                &mut length,
            )
        };
        if !nt_success(status) {
            complete(request, status, 0);
            continue;
        }
        let header = unsafe { &*input.cast::<FrameHeader>() };
        let Some(child) = (unsafe { crate::registry::PORTS.child(header.port) }) else {
            complete(request, wdk_sys::STATUS_NOT_FOUND, 0);
            continue;
        };
        let payload = unsafe { input.cast::<u8>().add(size_of::<FrameHeader>()) };
        let status = unsafe { crate::child::inject(child, payload, header.payload_size as usize) };
        if status == wdk_sys::STATUS_DEVICE_BUSY {
            let requeue = unsafe {
                call_unsafe_wdf_function_binding!(WdfRequestForwardToIoQueue, request, queue)
            };
            if !nt_success(requeue) {
                complete(request, requeue, 0);
            }
            break;
        }
        complete(request, status, if nt_success(status) { length } else { 0 });
    }
}

pub unsafe fn complete_pending_reads() {
    let queue: WDFQUEUE = PENDING_CONTROL_READS.load(Ordering::Acquire).cast();
    if queue.is_null() {
        return;
    }
    loop {
        let mut request: WDFREQUEST = null_mut();
        let status = unsafe {
            call_unsafe_wdf_function_binding!(WdfIoQueueRetrieveNextRequest, queue, &mut request)
        };
        if !nt_success(status) {
            break;
        }
        let mut output: PVOID = null_mut();
        let mut length = 0usize;
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfRequestRetrieveOutputBuffer,
                request,
                size_of::<FrameHeader>(),
                &mut output,
                &mut length,
            )
        };
        if !nt_success(status) {
            complete(request, status, 0);
            continue;
        }
        let status = unsafe { try_complete_read(request, length) };
        if status == STATUS_NO_MORE_ENTRIES {
            let requeue = unsafe {
                call_unsafe_wdf_function_binding!(WdfRequestForwardToIoQueue, request, queue)
            };
            if !nt_success(requeue) {
                complete(request, requeue, 0);
            }
            break;
        } else if !nt_success(status) {
            complete(request, status, 0);
        }
    }
}

fn request_is_owner(request: WDFREQUEST) -> bool {
    let file = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetFileObject, request) };
    !file.is_null() && DATA_OWNER.load(Ordering::Acquire) == file.cast()
}

unsafe fn read_input<T: Copy>(request: WDFREQUEST) -> Option<T> {
    let mut input: PVOID = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveInputBuffer,
            request,
            size_of::<T>(),
            &mut input,
            null_mut(),
        )
    };
    if !nt_success(status) {
        complete(request, status, 0);
        None
    } else {
        Some(unsafe { *input.cast::<T>() })
    }
}

unsafe fn write_output<T: Copy>(request: WDFREQUEST, output_size: usize, value: &T) {
    if output_size < size_of::<T>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    let mut output: PVOID = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveOutputBuffer,
            request,
            size_of::<T>(),
            &mut output,
            null_mut(),
        )
    };
    if !nt_success(status) {
        complete(request, status, 0);
        return;
    }
    unsafe { output.cast::<T>().write(*value) };
    complete(request, STATUS_SUCCESS, size_of::<T>());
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
