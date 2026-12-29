//! 模块职责：实现虚拟串口总线控制设备及用户态数据通道的 IOCTL 处理。

use core::mem::size_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

use com_abi::virtual_port::{
    AddPortRequest, AddPortResult, FrameHeader, IOCTL_ADD_PORT, IOCTL_CLAIM_DATA_CHANNEL,
    IOCTL_QUERY_PORTS, IOCTL_REMOVE_PORT, PortList, PortState, RemovePortRequest,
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
use crate::{complete, get_child_context};
use com_support::{ObjectAttributes, context_type_info};

// 常量或全局状态 WDF_IO_QUEUE_CONFIG_SIZE：保存长度、数量或容量限制。
const WDF_IO_QUEUE_CONFIG_SIZE: u32 = size_of::<WDF_IO_QUEUE_CONFIG>() as u32;
// 常量或全局状态 WDF_FILEOBJECT_CONFIG_SIZE：保存长度、数量或容量限制。
const WDF_FILEOBJECT_CONFIG_SIZE: u32 = size_of::<WDF_FILEOBJECT_CONFIG>() as u32;
// 常量或全局状态 WDF_TIMER_CONFIG_SIZE：保存长度、数量或容量限制。
const WDF_TIMER_CONFIG_SIZE: u32 = size_of::<WDF_TIMER_CONFIG>() as u32;
// 常量或全局状态 ADD_READY_POLL_MS：保存当前处理步骤所需的中间值。
const ADD_READY_POLL_MS: u32 = 100;
// 常量或全局状态 ADD_READY_MAX_POLLS：保存当前处理步骤所需的中间值。
const ADD_READY_MAX_POLLS: u16 = 100;
// 常量或全局状态 STATUS_IO_TIMEOUT：保存超时或时间边界。
const STATUS_IO_TIMEOUT: NTSTATUS = 0xC000_00B5u32 as NTSTATUS;

// 常量或全局状态 DATA_OWNER：记录对应条件或生命周期状态。
static DATA_OWNER: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());
// 常量或全局状态 PENDING_CONTROL_READS：保存当前处理步骤所需的中间值。
static PENDING_CONTROL_READS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());
// 常量或全局状态 PENDING_CONTROL_WRITES：保存当前处理步骤所需的中间值。
static PENDING_CONTROL_WRITES: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

/// 创建控制设备、符号链接、文件对象回调和默认 I/O 队列。
// 函数 create：创建并配置对应对象或设备资源。
pub unsafe fn create(driver: WDFDRIVER) -> NTSTATUS {
    // 局部变量 sddl_buffer：保存当前处理的二进制数据或缓冲区。
    let sddl_buffer = com_support::wide_null("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;AU)");
    // 局部变量 sddl：保存当前处理步骤所需的中间值。
    let mut sddl = com_support::unicode_string(&sddl_buffer);
    // 局部变量 init：保存当前处理步骤所需的中间值。
    let mut init = unsafe {
        call_unsafe_wdf_function_binding!(WdfControlDeviceInitAllocate, driver, &mut sddl)
    };
    if init.is_null() {
        return wdk_sys::STATUS_INSUFFICIENT_RESOURCES;
    }
    // 局部变量 name_buffer：保存当前处理的二进制数据或缓冲区。
    let name_buffer = com_support::wide_null(r"\Device\com-virtual");
    // 局部变量 name：保存名称、路径或文本配置值。
    let mut name = com_support::unicode_string(&name_buffer);
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 request_attributes：保存当前处理步骤所需的中间值。
    let mut request_attributes = ObjectAttributes::new(context_type_info!(ControlRequestContext));
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetRequestAttributes,
            init,
            request_attributes.as_wdf(),
        );
    }
    // 局部变量 file_config：保存当前请求、上下文或配置状态。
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
    // 局部变量 attributes：保存当前处理步骤所需的中间值。
    let mut attributes = ObjectAttributes::new(null_mut());
    attributes.execution_level = _WDF_EXECUTION_LEVEL::WdfExecutionLevelPassive;
    // 局部变量 device：保存对应的系统资源或同步对象句柄。
    let mut device: WDFDEVICE = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 link_buffer：保存当前处理的二进制数据或缓冲区。
    unsafe { com_monitor::lifetime::register(device, true) };
    let link_buffer = com_support::wide_null(r"\DosDevices\com-virtual");
    // 局部变量 link：保存当前处理步骤所需的中间值。
    let mut link = com_support::unicode_string(&link_buffer);
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfDeviceCreateSymbolicLink, device, &mut link)
    };
    if !nt_success(status) {
        return status;
    }

    // 局部变量 pending_config：保存当前请求、上下文或配置状态。
    let mut pending_config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchManual,
        PowerManaged: _WDF_TRI_STATE::WdfFalse,
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    // 局部变量 pending：记录对应条件或生命周期状态。
    let mut pending: WDFQUEUE = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 pending_write_config：保存当前请求、上下文或配置状态。
    let mut pending_write_config = pending_config;
    // 局部变量 pending_writes：保存当前处理步骤所需的中间值。
    let mut pending_writes: WDFQUEUE = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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

    // 局部变量 queue_config：保存当前请求、上下文或配置状态。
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
    // 局部变量 queue：保存对应的系统资源或同步对象句柄。
    let mut queue: WDFQUEUE = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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

// 函数 evt_file_create：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_file_create(_device: WDFDEVICE, request: WDFREQUEST, _file: WDFFILEOBJECT) {
    complete(request, STATUS_SUCCESS, 0);
}

// 函数 evt_file_cleanup：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_file_cleanup(file: WDFFILEOBJECT) {
    // 局部变量 owner：记录对应条件或生命周期状态。
    let owner = DATA_OWNER.load(Ordering::Acquire);
    if owner == file.cast() {
        // 局部变量 _：保存当前处理步骤所需的中间值。
        let _ = DATA_OWNER.compare_exchange(owner, null_mut(), Ordering::AcqRel, Ordering::Acquire);
    }
    for pending in [&PENDING_CONTROL_READS, &PENDING_CONTROL_WRITES] {
        // 局部变量 queue：保存对应的系统资源或同步对象句柄。
        let queue: WDFQUEUE = pending.load(Ordering::Acquire).cast();
        if !queue.is_null() {
            loop {
                // 局部变量 request：保存当前请求、上下文或配置状态。
                let mut request: WDFREQUEST = null_mut();
                // 局部变量 status：保存操作返回的状态码或结果。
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

// 函数 evt_file_close：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_file_close(_file: WDFFILEOBJECT) {}

// 函数 evt_read：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_read(_queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    if !request_is_owner(request) {
        complete(request, STATUS_INVALID_DEVICE_REQUEST, 0);
        return;
    }
    unsafe {
        match try_complete_read(request, length) {
            STATUS_NO_MORE_ENTRIES => {
                // 局部变量 queue：保存对应的系统资源或同步对象句柄。
                let queue: WDFQUEUE = PENDING_CONTROL_READS.load(Ordering::Acquire).cast();
                // 局部变量 status：保存操作返回的状态码或结果。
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

// 函数 evt_write：封装对应处理步骤，并集中管理其状态与错误边界。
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
        // 局部变量 input：保存当前处理的二进制数据或缓冲区。
        let mut input: PVOID = null_mut();
        // 局部变量 status：保存操作返回的状态码或结果。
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
        // 局部变量 header：保存当前处理步骤所需的中间值。
        let header = &*input.cast::<FrameHeader>();
        if !header.validate_for_injection(length) {
            complete(request, STATUS_INVALID_PARAMETER, 0);
            return;
        }
        // 局部变量 child：保存当前处理步骤所需的中间值。
        let Some(child) = crate::registry::PORTS.child(header.port) else {
            complete(request, wdk_sys::STATUS_NOT_FOUND, 0);
            return;
        };
        // 局部变量 payload：保存当前处理的二进制数据或缓冲区。
        let payload = input.cast::<u8>().add(size_of::<FrameHeader>());
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = crate::child::inject(child, payload, header.payload_size as usize);
        if status == wdk_sys::STATUS_DEVICE_BUSY {
            // 局部变量 queue：保存对应的系统资源或同步对象句柄。
            let queue: WDFQUEUE = PENDING_CONTROL_WRITES.load(Ordering::Acquire).cast();
            // 局部变量 status：保存操作返回的状态码或结果。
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

// 函数 evt_ioctl：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_ioctl(
    _queue: WDFQUEUE,
    request: WDFREQUEST,
    output_size: usize,
    input_size: usize,
    code: u32,
) {
    unsafe {
        match code {
            IOCTL_CLAIM_DATA_CHANNEL => ioctl_claim(request),
            IOCTL_ADD_PORT => ioctl_add(request, input_size, output_size),
            IOCTL_REMOVE_PORT => ioctl_remove(request, input_size),
            IOCTL_QUERY_PORTS => ioctl_query(request, output_size),
            _ => complete(request, STATUS_INVALID_DEVICE_REQUEST, 0),
        }
    }
}

/// 声明当前文件对象为系统唯一的数据通道所有者。
// 函数 ioctl_claim：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn ioctl_claim(request: WDFREQUEST) {
    // 局部变量 file：保存当前处理步骤所需的中间值。
    let file = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetFileObject, request) };
    if file.is_null() {
        complete(request, STATUS_INVALID_DEVICE_REQUEST, 0);
        return;
    }
    // 局部变量 owner：记录对应条件或生命周期状态。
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

/// 预留并枚举一个虚拟 COM 端口；必要时等待 PnP 就绪。
// 函数 ioctl_add：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn ioctl_add(request: WDFREQUEST, input_size: usize, output_size: usize) {
    if input_size < size_of::<AddPortRequest>() || output_size < size_of::<AddPortResult>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    // 局部变量 input：保存当前处理的二进制数据或缓冲区。
    let Some(input) = (unsafe { read_input::<AddPortRequest>(request) }) else {
        return;
    };
    // 局部变量 port、instance_id：分别保存本次解构得到的关联结果。
    let (port, instance_id) = match unsafe { crate::registry::PORTS.reserve(input.requested_port) }
    {
        Ok(value) => value,
        Err(status) => {
            complete(request, status, 0);
            return;
        }
    };
    // 局部变量 description：保存当前处理步骤所需的中间值。
    let mut description = ChildIdentification::new(port, instance_id);
    // 局部变量 list：保存当前处理步骤所需的中间值。
    let Some(list) = (unsafe { crate::registry::PORTS.child_list() }) else {
        unsafe { crate::registry::PORTS.clear(port, instance_id) };
        complete(request, wdk_sys::STATUS_DEVICE_NOT_READY, 0);
        return;
    };
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfChildListAddOrUpdateChildDescriptionAsPresent,
            list.0,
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

    // 局部变量 context：保存名称、路径或文本配置值。
    let context = unsafe { crate::get_control_request_context(request as WDFOBJECT) };
    unsafe {
        (*context).port = port;
        (*context).polls = 0;
        (*context).instance_id = instance_id;
        (*context).timer = null_mut();
    }
    // 局部变量 timer_config：保存当前请求、上下文或配置状态。
    let mut timer_config = WDF_TIMER_CONFIG {
        Size: WDF_TIMER_CONFIG_SIZE,
        EvtTimerFunc: Some(evt_add_ready_timer),
        Period: ADD_READY_POLL_MS,
        AutomaticSerialization: 0,
        ..WDF_TIMER_CONFIG::default()
    };
    // 局部变量 timer_attributes：保存当前处理步骤所需的中间值。
    let mut timer_attributes = ObjectAttributes::new(null_mut());
    timer_attributes.parent_object = request as WDFOBJECT;
    // 局部变量 timer：保存当前处理步骤所需的中间值。
    let mut timer: WDFTIMER = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfRequestMarkCancelableEx, request, Some(evt_add_cancel),)
    };
    if !nt_success(status) {
        unsafe { rollback_add(port, instance_id) };
        complete(request, status, 0);
        return;
    }
    unsafe {
        // 局部变量 _：保存当前处理步骤所需的中间值。
        let _ = call_unsafe_wdf_function_binding!(
            WdfTimerStart,
            timer,
            -((ADD_READY_POLL_MS as i64) * 10_000),
        );
    }
}

// 函数 evt_add_ready_timer：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe extern "C" fn evt_add_ready_timer(timer: WDFTIMER) {
    // 局部变量 request：保存当前请求、上下文或配置状态。
    let request =
        unsafe { call_unsafe_wdf_function_binding!(WdfTimerGetParentObject, timer) } as WDFREQUEST;
    // 局部变量 context：保存名称、路径或文本配置值。
    let context = unsafe { crate::get_control_request_context(request as WDFOBJECT) };
    // 局部变量 port：保存当前对象的编号、位置或唯一标识。
    let port = unsafe { (*context).port };
    // 局部变量 instance_id：保存当前对象的编号、位置或唯一标识。
    let instance_id = unsafe { (*context).instance_id };
    // 局部变量 state：保存当前请求、上下文或配置状态。
    let state = unsafe { crate::registry::PORTS.state_for_instance(port, instance_id) };
    if state == PortState::Ready as u8 {
        // 局部变量 status：保存操作返回的状态码或结果。
        let status =
            unsafe { call_unsafe_wdf_function_binding!(WdfRequestUnmarkCancelable, request) };
        if status == STATUS_CANCELLED {
            return;
        }
        unsafe {
            // 局部变量 _：保存当前处理步骤所需的中间值。
            let _ = call_unsafe_wdf_function_binding!(WdfTimerStop, timer, 0);
        }
        unsafe { complete_add(request, size_of::<AddPortResult>(), port, instance_id) };
        return;
    }
    if state == PortState::Empty as u8 || unsafe { (*context).polls } >= ADD_READY_MAX_POLLS {
        // 局部变量 status：保存操作返回的状态码或结果。
        let status =
            unsafe { call_unsafe_wdf_function_binding!(WdfRequestUnmarkCancelable, request) };
        if status == STATUS_CANCELLED {
            return;
        }
        unsafe {
            // 局部变量 _：保存当前处理步骤所需的中间值。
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

// 函数 evt_add_cancel：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe extern "C" fn evt_add_cancel(request: WDFREQUEST) {
    // 局部变量 context：保存名称、路径或文本配置值。
    let context = unsafe { crate::get_control_request_context(request as WDFOBJECT) };
    // 局部变量 timer：保存当前处理步骤所需的中间值。
    let timer = unsafe { (*context).timer };
    if !timer.is_null() {
        unsafe {
            // 局部变量 _：保存当前处理步骤所需的中间值。
            let _ = call_unsafe_wdf_function_binding!(WdfTimerStop, timer, 0);
        }
    }
    unsafe { rollback_add((*context).port, (*context).instance_id) };
    complete(request, STATUS_CANCELLED, 0);
}

/// 写回创建结果并完成已确认就绪的 ADD_PORT 请求。
// 函数 complete_add：完成挂起操作并回传状态和结果长度。
unsafe fn complete_add(request: WDFREQUEST, output_size: usize, port: u16, instance_id: u64) {
    // 局部变量 output：保存当前处理的二进制数据或缓冲区。
    let output = AddPortResult {
        assigned_port: port,
        state: PortState::Ready as u8,
        reserved: 0,
        instance_id,
    };
    unsafe { write_output(request, output_size, &output) };
}

/// 撤销尚未完成的端口创建并清理对应注册表槽位。
// 函数 rollback_add：回滚未完成操作产生的部分状态。
unsafe fn rollback_add(port: u16, instance_id: u64) {
    // 局部变量 description：保存当前处理步骤所需的中间值。
    let mut description = ChildIdentification::new(port, instance_id);
    // 局部变量 list：保存当前处理步骤所需的中间值。
    if let Some(list) = unsafe { crate::registry::PORTS.child_list() } {
        unsafe {
            // 局部变量 _：保存当前处理步骤所需的中间值。
            let _ = call_unsafe_wdf_function_binding!(
                WdfChildListUpdateChildDescriptionAsMissing,
                list.0,
                &mut description.header,
            );
        }
    }
    unsafe { crate::registry::PORTS.clear(port, instance_id) };
}

/// 标记单个或全部端口移除，并通知动态子列表撤销对应 PDO。
unsafe fn ioctl_remove(request: WDFREQUEST, input_size: usize) {
    if input_size < size_of::<RemovePortRequest>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    let Some(input) = (unsafe { read_input::<RemovePortRequest>(request) }) else {
        return;
    };
    let Some(list) = (unsafe { crate::registry::PORTS.child_list() }) else {
        complete(request, wdk_sys::STATUS_DEVICE_NOT_READY, 0);
        return;
    };
    if input.port == 0 {
        let mut final_status = STATUS_SUCCESS;
        while let Some((port, instance_id, child)) =
            unsafe { crate::registry::PORTS.begin_remove_next() }
        {
            if let Some(child_ref) = child {
                unsafe { crate::child::abort_for_removal(child_ref.0) };
            }
            let mut description = ChildIdentification::new(port, instance_id);
            let status = unsafe {
                call_unsafe_wdf_function_binding!(
                    WdfChildListUpdateChildDescriptionAsMissing,
                    list.0,
                    &mut description.header,
                )
            };
            if !nt_success(status) && status != STATUS_NO_MORE_ENTRIES && nt_success(final_status) {
                final_status = status;
            }
        }
        complete(request, final_status, 0);
        return;
    }
    let (instance_id, child) = match unsafe { crate::registry::PORTS.begin_remove(input.port) } {
        Ok(value) => value,
        Err(status) => {
            complete(request, status, 0);
            return;
        }
    };
    if let Some(child_ref) = child {
        unsafe { crate::child::abort_for_removal(child_ref.0) };
    }
    let mut description = ChildIdentification::new(input.port, instance_id);
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfChildListUpdateChildDescriptionAsMissing,
            list.0,
            &mut description.header,
        )
    };
    if !nt_success(status) {
        complete(request, status, 0);
    } else {
        complete(request, STATUS_SUCCESS, 0);
    }
}

/// 返回所有非空虚拟端口的状态快照和排队字节数。
// 函数 ioctl_query：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn ioctl_query(request: WDFREQUEST, output_size: usize) {
    if output_size < size_of::<PortList>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    // 局部变量 output：保存当前处理的二进制数据或缓冲区。
    let mut output: PVOID = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 list：保存当前处理步骤所需的中间值。
    let list = output.cast::<PortList>();
    unsafe {
        list.cast::<u8>().write_bytes(0, size_of::<PortList>());
        crate::registry::PORTS.query(&mut *list);
        for index in 0..(*list).count as usize {
            // 局部变量 entry：保存当前处理步骤所需的中间值。
            let entry = &mut (*list).ports[index];
            entry.tx_queued = crate::outbound::OUTBOUND.queued_for_port(entry.port);
            if let Some(child) = crate::registry::PORTS.child(entry.port) {
                // 局部变量 context：保存名称、路径或文本配置值。
                let context = get_child_context(child as WDFOBJECT);
                call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*context).rx_lock);
                entry.rx_queued = (*context).rx_count.min(u32::MAX as usize) as u32;
                call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock);
            }
        }
    }
    complete(request, STATUS_SUCCESS, size_of::<PortList>());
}

/// 尝试用发送环中的完整帧满足一次控制通道读取。
// 函数 try_complete_read：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn try_complete_read(request: WDFREQUEST, output_size: usize) -> NTSTATUS {
    // 局部变量 output：保存当前处理的二进制数据或缓冲区。
    let mut output: PVOID = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 written：保存当前处理步骤所需的中间值。
    let mut written = 0usize;
    // 局部变量 status：保存操作返回的状态码或结果。
    let status =
        unsafe { crate::outbound::OUTBOUND.pop_into(output.cast(), output_size, &mut written) };
    if nt_success(status) {
        complete(request, STATUS_SUCCESS, written);
        unsafe { crate::child::complete_pending_writes_all() };
        unsafe { crate::child::signal_tx_empty_ports() };
    }
    status
}

/// 在端口接收队列释放空间后重试挂起的控制通道写入。
// 函数 complete_pending_writes：完成挂起操作并回传状态和结果长度。
pub fn complete_pending_writes() {
    // 局部变量 queue：保存对应的系统资源或同步对象句柄。
    let queue: WDFQUEUE = PENDING_CONTROL_WRITES.load(Ordering::Acquire).cast();
    if queue.is_null() {
        return;
    }
    loop {
        // 局部变量 request：保存当前请求、上下文或配置状态。
        let mut request: WDFREQUEST = null_mut();
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe {
            call_unsafe_wdf_function_binding!(WdfIoQueueRetrieveNextRequest, queue, &mut request)
        };
        if !nt_success(status) {
            break;
        }
        // 局部变量 input：保存当前处理的二进制数据或缓冲区。
        let mut input: PVOID = null_mut();
        // 局部变量 length：保存长度、数量或容量限制。
        let mut length = 0usize;
        // 局部变量 status：保存操作返回的状态码或结果。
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
        // 局部变量 header：保存当前处理步骤所需的中间值。
        let header = unsafe { &*input.cast::<FrameHeader>() };
        // 局部变量 child：保存当前处理步骤所需的中间值。
        let Some(child) = (unsafe { crate::registry::PORTS.child(header.port) }) else {
            complete(request, wdk_sys::STATUS_NOT_FOUND, 0);
            continue;
        };
        // 局部变量 payload：保存当前处理的二进制数据或缓冲区。
        let payload = unsafe { input.cast::<u8>().add(size_of::<FrameHeader>()) };
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe { crate::child::inject(child, payload, header.payload_size as usize) };
        if status == wdk_sys::STATUS_DEVICE_BUSY {
            // 局部变量 requeue：保存对应的系统资源或同步对象句柄。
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

/// 在新发送帧入队后重试挂起的控制通道读取。
// 函数 complete_pending_reads：完成挂起操作并回传状态和结果长度。
pub unsafe fn complete_pending_reads() {
    // 局部变量 queue：保存对应的系统资源或同步对象句柄。
    let queue: WDFQUEUE = PENDING_CONTROL_READS.load(Ordering::Acquire).cast();
    if queue.is_null() {
        return;
    }
    loop {
        // 局部变量 request：保存当前请求、上下文或配置状态。
        let mut request: WDFREQUEST = null_mut();
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe {
            call_unsafe_wdf_function_binding!(WdfIoQueueRetrieveNextRequest, queue, &mut request)
        };
        if !nt_success(status) {
            break;
        }
        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        let mut output: PVOID = null_mut();
        // 局部变量 length：保存长度、数量或容量限制。
        let mut length = 0usize;
        // 局部变量 status：保存操作返回的状态码或结果。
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
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe { try_complete_read(request, length) };
        if status == STATUS_NO_MORE_ENTRIES {
            // 局部变量 requeue：保存对应的系统资源或同步对象句柄。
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

/// 判断请求所属文件对象是否持有独占数据通道。
// 函数 request_is_owner：封装对应处理步骤，并集中管理其状态与错误边界。
fn request_is_owner(request: WDFREQUEST) -> bool {
    // 局部变量 file：保存当前处理步骤所需的中间值。
    let file = unsafe { call_unsafe_wdf_function_binding!(WdfRequestGetFileObject, request) };
    !file.is_null() && DATA_OWNER.load(Ordering::Acquire) == file.cast()
}

/// 从 METHOD_BUFFERED 请求读取一个定长 ABI 值。
// 函数 read_input：读取并解析输入数据，返回校验后的结果。
unsafe fn read_input<T: Copy>(request: WDFREQUEST) -> Option<T> {
    // 局部变量 input：保存当前处理的二进制数据或缓冲区。
    let mut input: PVOID = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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

/// 把定长 ABI 值写入请求输出缓冲区并完成请求。
// 函数 write_output：编码或写入目标数据结构。
unsafe fn write_output<T: Copy>(request: WDFREQUEST, output_size: usize, value: &T) {
    if output_size < size_of::<T>() {
        complete(request, STATUS_BUFFER_TOO_SMALL, 0);
        return;
    }
    // 局部变量 output：保存当前处理的二进制数据或缓冲区。
    let mut output: PVOID = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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


