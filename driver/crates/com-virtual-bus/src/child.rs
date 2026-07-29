use core::cmp::min;
use core::mem::size_of;
use core::ptr::{copy_nonoverlapping, null_mut};

use com_virtual_abi::PORT_RX_CAPACITY;
use wdk::{nt_success, println};
use wdk_sys::{
    _POOL_TYPE, _WDF_FILEOBJECT_CLASS, _WDF_IO_QUEUE_DISPATCH_TYPE, _WDF_TRI_STATE, KEY_SET_VALUE,
    NTSTATUS, PLUGPLAY_REGKEY_DEVICE, PVOID, STATUS_BUFFER_TOO_SMALL, STATUS_DEVICE_BUSY,
    STATUS_INVALID_DEVICE_REQUEST, STATUS_INVALID_PARAMETER, STATUS_NO_MORE_ENTRIES,
    STATUS_SUCCESS, UNICODE_STRING, WDF_CHILD_IDENTIFICATION_DESCRIPTION_HEADER,
    WDF_FILEOBJECT_CONFIG, WDF_IO_QUEUE_CONFIG, WDF_NO_OBJECT_ATTRIBUTES, WDFCHILDLIST, WDFDEVICE,
    WDFDEVICE_INIT, WDFFILEOBJECT, WDFKEY, WDFMEMORY, WDFOBJECT, WDFQUEUE, WDFREQUEST, WDFSPINLOCK,
    call_unsafe_wdf_function_binding,
};

use crate::serial::*;
use crate::wdf_compat::ObjectAttributes;
use crate::wdf_context::context_type_info;
use crate::{ChildContext, complete};

const RX_TAG: u32 = u32::from_be_bytes(*b"rxvC");
const WDF_IO_QUEUE_CONFIG_SIZE: u32 = size_of::<WDF_IO_QUEUE_CONFIG>() as u32;
const WDF_FILEOBJECT_CONFIG_SIZE: u32 = size_of::<WDF_FILEOBJECT_CONFIG>() as u32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ChildIdentification {
    pub header: WDF_CHILD_IDENTIFICATION_DESCRIPTION_HEADER,
    pub port: u16,
    pub reserved: u16,
    pub instance_id: u64,
}

impl ChildIdentification {
    pub fn new(port: u16, instance_id: u64) -> Self {
        Self {
            header: WDF_CHILD_IDENTIFICATION_DESCRIPTION_HEADER {
                IdentificationDescriptionSize: size_of::<Self>() as u32,
            },
            port,
            reserved: 0,
            instance_id,
        }
    }
}

pub unsafe extern "C" fn evt_child_create(
    _list: WDFCHILDLIST,
    description: *mut WDF_CHILD_IDENTIFICATION_DESCRIPTION_HEADER,
    child_init: *mut WDFDEVICE_INIT,
) -> NTSTATUS {
    if description.is_null() || child_init.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let description = unsafe { &*description.cast::<ChildIdentification>() };
    let device_id_buffer = wide_null(r"COMVIRTUAL\PORT");
    let mut device_id = unicode_string(&device_id_buffer);
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfPdoInitAssignDeviceID, child_init, &mut device_id)
    };
    if !nt_success(status) {
        return status;
    }
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfPdoInitAddHardwareID, child_init, &mut device_id)
    };
    if !nt_success(status) {
        return status;
    }

    let mut instance_buffer = [0u16; 64];
    format_instance_id(&mut instance_buffer, description.instance_id);
    let mut instance_id = unicode_string(&instance_buffer);
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfPdoInitAssignInstanceID, child_init, &mut instance_id,)
    };
    if !nt_success(status) {
        return status;
    }

    let mut text_buffer = [0u16; 64];
    copy_wide(&mut text_buffer, "com-tool virtual serial port ");
    append_wide(
        &mut text_buffer,
        &com_virtual_abi::format_port_number(description.port),
    );
    let mut device_text = unicode_string(&text_buffer);
    let location_buffer = wide_null("com-tool bus");
    let mut location = unicode_string(&location_buffer);
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfPdoInitAddDeviceText,
            child_init,
            &mut device_text,
            &mut location,
            0x0409,
        )
    };
    if !nt_success(status) {
        return status;
    }
    unsafe { call_unsafe_wdf_function_binding!(WdfPdoInitSetDefaultLocale, child_init, 0x0409) };

    let mut file_config = WDF_FILEOBJECT_CONFIG {
        Size: WDF_FILEOBJECT_CONFIG_SIZE,
        EvtDeviceFileCreate: Some(evt_child_file_create),
        EvtFileClose: Some(evt_child_file_close),
        EvtFileCleanup: None,
        FileObjectClass: _WDF_FILEOBJECT_CLASS::WdfFileObjectWdfCannotUseFsContexts,
        AutoForwardCleanupClose: 0,
    };
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetFileObjectConfig,
            child_init,
            &mut file_config,
            WDF_NO_OBJECT_ATTRIBUTES,
        );
    }

    let mut attributes = ObjectAttributes::new(context_type_info!(ChildContext));
    attributes.evt_cleanup_callback = Some(evt_child_cleanup);
    let mut device: WDFDEVICE = null_mut();
    let mut init = child_init;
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

    let status = unsafe { initialize_context(device, description.port, description.instance_id) };
    if !nt_success(status) {
        return status;
    }
    let status = unsafe { assign_port_name(device, description.port) };
    if !nt_success(status) {
        return status;
    }
    let status = create_queues(device);
    if !nt_success(status) {
        return status;
    }
    unsafe {
        crate::registry::PORTS.attach_child(description.port, description.instance_id, device)
    };
    println!(
        "[com-tool/virtual] child COM{} instance {} created",
        description.port, description.instance_id
    );
    STATUS_SUCCESS
}

extern "C" fn evt_child_file_create(device: WDFDEVICE, request: WDFREQUEST, _file: WDFFILEOBJECT) {
    unsafe {
        let context = crate::get_child_context(device as WDFOBJECT);
        crate::registry::PORTS.set_open((*context).port, true);
    }
    complete(request, STATUS_SUCCESS, 0);
}

extern "C" fn evt_child_file_close(file: WDFFILEOBJECT) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfFileObjectGetDevice, file);
        let context = crate::get_child_context(device as WDFOBJECT);
        crate::registry::PORTS.set_open((*context).port, false);
        purge(
            context,
            SERIAL_PURGE_TXABORT
                | SERIAL_PURGE_RXABORT
                | SERIAL_PURGE_TXCLEAR
                | SERIAL_PURGE_RXCLEAR,
        );
    }
}

unsafe fn initialize_context(device: WDFDEVICE, port: u16, instance_id: u64) -> NTSTATUS {
    let mut memory: WDFMEMORY = null_mut();
    let mut buffer: PVOID = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfMemoryCreate,
            WDF_NO_OBJECT_ATTRIBUTES,
            _POOL_TYPE::NonPagedPoolNx,
            RX_TAG,
            PORT_RX_CAPACITY,
            &mut memory,
            &mut buffer,
        )
    };
    if !nt_success(status) {
        return status;
    }
    let mut lock: WDFSPINLOCK = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfSpinLockCreate, WDF_NO_OBJECT_ATTRIBUTES, &mut lock,)
    };
    if !nt_success(status) {
        return status;
    }
    let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
    unsafe {
        (*context).port = port;
        (*context).instance_id = instance_id;
        (*context).rx_memory = memory;
        (*context).rx_buffer = buffer.cast();
        (*context).rx_lock = lock;
        (*context).rx_head = 0;
        (*context).rx_count = 0;
        (*context).pending_reads = null_mut();
        (*context).pending_writes = null_mut();
        (*context).pending_waits = null_mut();
        (*context).settings = SerialSettings::defaults();
        core::ptr::write_bytes((*context).rx_buffer, 0, PORT_RX_CAPACITY);
    }
    STATUS_SUCCESS
}

fn create_queues(device: WDFDEVICE) -> NTSTATUS {
    let mut read_config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchManual,
        PowerManaged: _WDF_TRI_STATE::WdfFalse,
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    let mut pending_reads: WDFQUEUE = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut read_config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut pending_reads,
        )
    };
    if !nt_success(status) {
        return status;
    }
    let mut wait_config = read_config;
    let mut pending_writes: WDFQUEUE = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut wait_config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut pending_writes,
        )
    };
    if !nt_success(status) {
        return status;
    }
    let mut pending_waits: WDFQUEUE = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut wait_config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut pending_waits,
        )
    };
    if !nt_success(status) {
        return status;
    }
    unsafe {
        let context = crate::get_child_context(device as WDFOBJECT);
        (*context).pending_reads = pending_reads;
        (*context).pending_writes = pending_writes;
        (*context).pending_waits = pending_waits;
    }

    let mut config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchParallel,
        PowerManaged: _WDF_TRI_STATE::WdfUseDefault,
        DefaultQueue: 1,
        EvtIoRead: Some(evt_serial_read),
        EvtIoWrite: Some(evt_serial_write),
        EvtIoDeviceControl: Some(evt_serial_ioctl),
        EvtIoInternalDeviceControl: Some(evt_serial_ioctl),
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

extern "C" fn evt_serial_write(queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        let context = crate::get_child_context(device as WDFOBJECT);
        let mut buffer: PVOID = null_mut();
        let status = call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveInputBuffer,
            request,
            if length == 0 { 0 } else { 1 },
            &mut buffer,
            null_mut(),
        );
        if !nt_success(status) && length != 0 {
            complete(request, status, 0);
            return;
        }
        let status = crate::outbound::OUTBOUND.push((*context).port, buffer.cast(), length);
        if nt_success(status) {
            complete(request, STATUS_SUCCESS, length);
            crate::control::complete_pending_reads();
        } else if status == STATUS_DEVICE_BUSY {
            let status = call_unsafe_wdf_function_binding!(
                WdfRequestForwardToIoQueue,
                request,
                (*context).pending_writes,
            );
            if !nt_success(status) {
                complete(request, status, 0);
            }
        } else {
            complete(request, status, 0);
        }
    }
}

extern "C" fn evt_serial_read(queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        let context = crate::get_child_context(device as WDFOBJECT);
        match complete_one_read(context, request, length) {
            STATUS_NO_MORE_ENTRIES => {
                let timeouts = (*context).settings.timeouts;
                if timeouts.read_interval_timeout == u32::MAX
                    && timeouts.read_total_timeout_multiplier == 0
                    && timeouts.read_total_timeout_constant == 0
                {
                    complete(request, STATUS_SUCCESS, 0);
                    return;
                }
                let status = call_unsafe_wdf_function_binding!(
                    WdfRequestForwardToIoQueue,
                    request,
                    (*context).pending_reads,
                );
                if !nt_success(status) {
                    complete(request, status, 0);
                }
            }
            status if !nt_success(status) => complete(request, status, 0),
            _ => crate::control::complete_pending_writes(),
        }
    }
}

unsafe fn complete_one_read(
    context: *mut ChildContext,
    request: WDFREQUEST,
    length: usize,
) -> NTSTATUS {
    if length == 0 {
        complete(request, STATUS_SUCCESS, 0);
        return STATUS_SUCCESS;
    }
    let mut output: PVOID = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRequestRetrieveOutputBuffer,
            request,
            1,
            &mut output,
            null_mut(),
        )
    };
    if !nt_success(status) {
        return status;
    }
    unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*context).rx_lock) };
    let available = unsafe { (*context).rx_count };
    if available == 0 {
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock) };
        return STATUS_NO_MORE_ENTRIES;
    }
    let count = min(length, available);
    for index in 0..count {
        let source = unsafe { ((*context).rx_head + index) % PORT_RX_CAPACITY };
        unsafe { *output.cast::<u8>().add(index) = *(*context).rx_buffer.add(source) };
    }
    unsafe {
        (*context).rx_head = ((*context).rx_head + count) % PORT_RX_CAPACITY;
        (*context).rx_count -= count;
        call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock);
    }
    complete(request, STATUS_SUCCESS, count);
    STATUS_SUCCESS
}

pub unsafe fn complete_pending_writes_all() {
    for port in 1..=com_virtual_abi::MAX_PORTS as u16 {
        if let Some(device) = unsafe { crate::registry::PORTS.child(port) } {
            let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
            unsafe { complete_pending_writes(context) };
        }
    }
}

pub unsafe fn signal_tx_empty_ports() {
    for port in 1..=com_virtual_abi::MAX_PORTS as u16 {
        if unsafe { crate::outbound::OUTBOUND.queued_for_port(port) } != 0 {
            continue;
        }
        if let Some(device) = unsafe { crate::registry::PORTS.child(port) } {
            let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
            unsafe { signal_wait_event(context, SERIAL_EV_TXEMPTY) };
        }
    }
}

unsafe fn complete_pending_writes(context: *mut ChildContext) {
    loop {
        let mut request: WDFREQUEST = null_mut();
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfIoQueueRetrieveNextRequest,
                (*context).pending_writes,
                &mut request,
            )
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
                0,
                &mut input,
                &mut length,
            )
        };
        if !nt_success(status) {
            complete(request, status, 0);
            continue;
        }
        let status =
            unsafe { crate::outbound::OUTBOUND.push((*context).port, input.cast(), length) };
        if status == STATUS_DEVICE_BUSY {
            let requeue = unsafe {
                call_unsafe_wdf_function_binding!(
                    WdfRequestForwardToIoQueue,
                    request,
                    (*context).pending_writes,
                )
            };
            if !nt_success(requeue) {
                complete(request, requeue, 0);
            }
            break;
        }
        complete(request, status, if nt_success(status) { length } else { 0 });
        if nt_success(status) {
            unsafe { crate::control::complete_pending_reads() };
        }
    }
}

pub unsafe fn inject(device: WDFDEVICE, payload: *const u8, length: usize) -> NTSTATUS {
    let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
    unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*context).rx_lock) };
    let free = PORT_RX_CAPACITY - unsafe { (*context).rx_count };
    if length > free {
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock) };
        return STATUS_DEVICE_BUSY;
    }
    for index in 0..length {
        let destination =
            unsafe { ((*context).rx_head + (*context).rx_count + index) % PORT_RX_CAPACITY };
        unsafe { *(*context).rx_buffer.add(destination) = *payload.add(index) };
    }
    unsafe {
        (*context).rx_count += length;
        call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock);
        complete_pending_reads(context);
        signal_wait_event(context, SERIAL_EV_RXCHAR);
    }
    STATUS_SUCCESS
}

unsafe fn complete_pending_reads(context: *mut ChildContext) {
    loop {
        let mut request: WDFREQUEST = null_mut();
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfIoQueueRetrieveNextRequest,
                (*context).pending_reads,
                &mut request,
            )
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
                1,
                &mut output,
                &mut length,
            )
        };
        if !nt_success(status) {
            complete(request, status, 0);
            continue;
        }
        let status = unsafe { complete_one_read(context, request, length) };
        if status == STATUS_NO_MORE_ENTRIES {
            let requeue = unsafe {
                call_unsafe_wdf_function_binding!(
                    WdfRequestForwardToIoQueue,
                    request,
                    (*context).pending_reads,
                )
            };
            if !nt_success(requeue) {
                complete(request, requeue, 0);
            }
            break;
        }
    }
}

extern "C" fn evt_serial_ioctl(
    queue: WDFQUEUE,
    request: WDFREQUEST,
    output_size: usize,
    input_size: usize,
    code: u32,
) {
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        let context = crate::get_child_context(device as WDFOBJECT);
        match code {
            com_virtual_abi::IOCTL_INTERNAL_PORT_READY => {
                crate::registry::PORTS.mark_ready((*context).port, (*context).instance_id);
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_SET_BAUD_RATE => {
                set_value::<SerialBaudRate>(request, input_size, &mut (*context).settings.baud)
            }
            IOCTL_SERIAL_GET_BAUD_RATE => {
                get_value(request, output_size, &(*context).settings.baud)
            }
            IOCTL_SERIAL_SET_LINE_CONTROL => {
                set_value::<SerialLineControl>(request, input_size, &mut (*context).settings.line)
            }
            IOCTL_SERIAL_GET_LINE_CONTROL => {
                get_value(request, output_size, &(*context).settings.line)
            }
            IOCTL_SERIAL_SET_TIMEOUTS => {
                set_value::<SerialTimeouts>(request, input_size, &mut (*context).settings.timeouts)
            }
            IOCTL_SERIAL_GET_TIMEOUTS => {
                get_value(request, output_size, &(*context).settings.timeouts)
            }
            IOCTL_SERIAL_SET_CHARS => {
                set_value::<SerialChars>(request, input_size, &mut (*context).settings.chars)
            }
            IOCTL_SERIAL_GET_CHARS => get_value(request, output_size, &(*context).settings.chars),
            IOCTL_SERIAL_SET_HANDFLOW => {
                set_value::<SerialHandflow>(request, input_size, &mut (*context).settings.handflow)
            }
            IOCTL_SERIAL_GET_HANDFLOW => {
                get_value(request, output_size, &(*context).settings.handflow)
            }
            IOCTL_SERIAL_SET_WAIT_MASK => {
                let mut mask = 0u32;
                if copy_input(request, &mut mask) {
                    (*context).settings.wait_mask = mask;
                    complete_wait_with(context, 0);
                    complete(request, STATUS_SUCCESS, 0);
                }
            }
            IOCTL_SERIAL_GET_WAIT_MASK => {
                get_value(request, output_size, &(*context).settings.wait_mask)
            }
            IOCTL_SERIAL_WAIT_ON_MASK => {
                if output_size < size_of::<u32>() {
                    complete(request, STATUS_BUFFER_TOO_SMALL, 0);
                } else {
                    let status = call_unsafe_wdf_function_binding!(
                        WdfRequestForwardToIoQueue,
                        request,
                        (*context).pending_waits,
                    );
                    if !nt_success(status) {
                        complete(request, status, 0);
                    }
                }
            }
            IOCTL_SERIAL_SET_DTR => {
                (*context).settings.dtr_rts |= SERIAL_DTR_STATE;
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_CLR_DTR => {
                (*context).settings.dtr_rts &= !SERIAL_DTR_STATE;
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_SET_RTS => {
                (*context).settings.dtr_rts |= SERIAL_RTS_STATE;
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_CLR_RTS => {
                (*context).settings.dtr_rts &= !SERIAL_RTS_STATE;
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_GET_DTRRTS => {
                get_value(request, output_size, &(*context).settings.dtr_rts)
            }
            IOCTL_SERIAL_SET_BREAK_ON => {
                (*context).settings.break_on = 1;
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_SET_BREAK_OFF => {
                (*context).settings.break_on = 0;
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_GET_MODEMSTATUS => {
                let modem = SERIAL_MSR_CTS | SERIAL_MSR_DSR | SERIAL_MSR_DCD;
                get_value(request, output_size, &modem);
            }
            IOCTL_SERIAL_GET_COMMSTATUS => {
                let status = SerialStatus {
                    amount_in_in_queue: rx_count(context),
                    amount_in_out_queue: crate::outbound::OUTBOUND.queued_for_port((*context).port),
                    ..SerialStatus::default()
                };
                get_value(request, output_size, &status);
            }
            IOCTL_SERIAL_GET_PROPERTIES => {
                let properties = SerialCommProp {
                    packet_length: size_of::<SerialCommProp>() as u16,
                    packet_version: 2,
                    max_tx_queue: 0,
                    max_rx_queue: PORT_RX_CAPACITY as u32,
                    max_baud: 0x1000_0000,
                    prov_sub_type: 1,
                    prov_capabilities: 0x01ff,
                    settable_params: 0x007f,
                    settable_baud: u32::MAX,
                    settable_data: 0x001e,
                    settable_stop_parity: 0x1f07,
                    current_rx_queue: PORT_RX_CAPACITY as u32,
                    ..SerialCommProp::default()
                };
                get_value(request, output_size, &properties);
            }
            IOCTL_SERIAL_PURGE => {
                let mut mask = 0u32;
                if copy_input(request, &mut mask) {
                    let valid = SERIAL_PURGE_TXABORT
                        | SERIAL_PURGE_RXABORT
                        | SERIAL_PURGE_TXCLEAR
                        | SERIAL_PURGE_RXCLEAR;
                    if mask & !valid != 0 {
                        complete(request, STATUS_INVALID_PARAMETER, 0);
                    } else {
                        purge(context, mask);
                        complete(request, STATUS_SUCCESS, 0);
                    }
                }
            }
            IOCTL_SERIAL_RESET_DEVICE => {
                purge(
                    context,
                    SERIAL_PURGE_TXABORT
                        | SERIAL_PURGE_RXABORT
                        | SERIAL_PURGE_TXCLEAR
                        | SERIAL_PURGE_RXCLEAR,
                );
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_IMMEDIATE_CHAR => {
                let mut ch = 0u8;
                if copy_input(request, &mut ch) {
                    let status = crate::outbound::OUTBOUND.push((*context).port, &ch, 1);
                    complete(request, status, usize::from(nt_success(status)));
                    if nt_success(status) {
                        crate::control::complete_pending_reads();
                    }
                }
            }
            IOCTL_SERIAL_SET_QUEUE_SIZE => {
                let mut requested = SerialQueueSize::default();
                if copy_input(request, &mut requested) {
                    complete(request, STATUS_SUCCESS, 0);
                }
            }
            IOCTL_SERIAL_SET_XON | IOCTL_SERIAL_SET_XOFF => complete(request, STATUS_SUCCESS, 0),
            _ => complete(request, STATUS_INVALID_DEVICE_REQUEST, 0),
        }
    }
}

unsafe fn set_value<T: Copy>(request: WDFREQUEST, input_size: usize, target: &mut T) {
    if input_size < size_of::<T>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    if unsafe { copy_input(request, target) } {
        complete(request, STATUS_SUCCESS, 0);
    }
}

unsafe fn get_value<T: Copy>(request: WDFREQUEST, output_size: usize, value: &T) {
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
    unsafe { copy_nonoverlapping(value as *const T, output.cast::<T>(), 1) };
    complete(request, STATUS_SUCCESS, size_of::<T>());
}

unsafe fn copy_input<T: Copy>(request: WDFREQUEST, target: &mut T) -> bool {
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
        false
    } else {
        unsafe { copy_nonoverlapping(input.cast::<T>(), target, 1) };
        true
    }
}

unsafe fn signal_wait_event(context: *mut ChildContext, event: u32) {
    if unsafe { (*context).settings.wait_mask & event } != 0 {
        unsafe { complete_wait_with(context, event) };
    }
}

unsafe fn complete_wait_with(context: *mut ChildContext, event: u32) {
    let mut request: WDFREQUEST = null_mut();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueRetrieveNextRequest,
            (*context).pending_waits,
            &mut request,
        )
    };
    if nt_success(status) {
        unsafe { get_value(request, size_of::<u32>(), &event) };
    }
}

unsafe fn purge(context: *mut ChildContext, mask: u32) {
    if mask & SERIAL_PURGE_RXCLEAR != 0 {
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*context).rx_lock) };
        unsafe {
            (*context).rx_head = 0;
            (*context).rx_count = 0;
            call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock);
        }
    }
    if mask & SERIAL_PURGE_TXCLEAR != 0 {
        unsafe { crate::outbound::OUTBOUND.clear_port((*context).port) };
    }
    if mask & SERIAL_PURGE_RXABORT != 0 {
        unsafe {
            call_unsafe_wdf_function_binding!(
                WdfIoQueuePurge,
                (*context).pending_reads,
                None,
                null_mut(),
            );
        }
    }
    if mask & SERIAL_PURGE_TXABORT != 0 {
        unsafe {
            call_unsafe_wdf_function_binding!(
                WdfIoQueuePurge,
                (*context).pending_writes,
                None,
                null_mut(),
            );
        }
    }
    unsafe { complete_wait_with(context, 0) };
}

unsafe fn rx_count(context: *mut ChildContext) -> u32 {
    unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*context).rx_lock) };
    let count = unsafe { (*context).rx_count.min(u32::MAX as usize) as u32 };
    unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock) };
    count
}

extern "C" fn evt_child_cleanup(object: WDFOBJECT) {
    unsafe {
        let context = crate::get_child_context(object);
        crate::registry::PORTS.clear((*context).port, (*context).instance_id);
    }
}

unsafe fn assign_port_name(device: WDFDEVICE, port: u16) -> NTSTATUS {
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
    let name_buffer = wide_null("PortName");
    let mut name = unicode_string(&name_buffer);
    let value_buffer = com_virtual_abi::format_port_number(port);
    let mut value = unicode_string(&value_buffer);
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRegistryAssignUnicodeString,
            key,
            &mut name,
            &mut value,
        )
    };
    unsafe { call_unsafe_wdf_function_binding!(WdfRegistryClose, key) };
    status
}

fn format_instance_id(output: &mut [u16; 64], value: u64) {
    copy_wide(output, "PORT_");
    let mut digits = [0u16; 20];
    let mut number = value;
    let mut count = 0usize;
    loop {
        digits[count] = b'0' as u16 + (number % 10) as u16;
        count += 1;
        number /= 10;
        if number == 0 {
            break;
        }
    }
    let mut cursor = output
        .iter()
        .position(|ch| *ch == 0)
        .unwrap_or(output.len());
    while count != 0 && cursor < output.len() - 1 {
        count -= 1;
        output[cursor] = digits[count];
        cursor += 1;
    }
}

fn wide_null(value: &str) -> [u16; 64] {
    let mut output = [0u16; 64];
    copy_wide(&mut output, value);
    output
}

fn copy_wide<const N: usize>(output: &mut [u16; N], value: &str) {
    for (index, ch) in value.encode_utf16().take(N - 1).enumerate() {
        output[index] = ch;
    }
}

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
