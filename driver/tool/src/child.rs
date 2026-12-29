//! 模块职责：实现虚拟串口子设备的队列、串口 IOCTL、收发缓冲和等待事件。

use core::cmp::min;
use core::mem::size_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU8, Ordering};

use com_abi::virtual_port::PORT_RX_CAPACITY;
use wdk::{nt_success, println};
use wdk_sys::{
    _POOL_TYPE, _WDF_FILEOBJECT_CLASS, _WDF_IO_QUEUE_DISPATCH_TYPE, _WDF_TRI_STATE, IRP_MJ_PNP,
    IRP_MN_QUERY_BUS_INFORMATION, IRP_MN_QUERY_DEVICE_TEXT, IRP_MN_QUERY_RESOURCE_REQUIREMENTS,
    IRP_MN_QUERY_RESOURCES, KEY_SET_VALUE, NTSTATUS, PASSIVE_LEVEL, PIRP, PLUGPLAY_REGKEY_DEVICE,
    PVOID, STATUS_BUFFER_TOO_SMALL, STATUS_CANCELLED, STATUS_DEVICE_BUSY,
    STATUS_INVALID_DEVICE_REQUEST, STATUS_INVALID_PARAMETER, STATUS_NO_MORE_ENTRIES,
    STATUS_SUCCESS, WDF_CHILD_IDENTIFICATION_DESCRIPTION_HEADER, WDF_DEVICE_PNP_CAPABILITIES,
    WDF_FILEOBJECT_CONFIG, WDF_IO_QUEUE_CONFIG, WDF_NO_OBJECT_ATTRIBUTES,
    WDF_PNPPOWER_EVENT_CALLBACKS, WDFCHILDLIST, WDFDEVICE, WDFDEVICE_INIT, WDFFILEOBJECT, WDFKEY,
    WDFMEMORY, WDFOBJECT, WDFQUEUE, WDFREQUEST, WDFSPINLOCK, call_unsafe_wdf_function_binding,
};

use crate::serial::*;
use crate::{ChildContext, complete};
use com_support::{ObjectAttributes, Request, context_type_info};

// 常量或全局状态 RX_TAG：保存当前处理步骤所需的中间值。
const RX_TAG: u32 = u32::from_be_bytes(*b"rxvC");
// 常量或全局状态 WDF_IO_QUEUE_CONFIG_SIZE：保存长度、数量或容量限制。
const WDF_IO_QUEUE_CONFIG_SIZE: u32 = size_of::<WDF_IO_QUEUE_CONFIG>() as u32;
// 常量或全局状态 WDF_FILEOBJECT_CONFIG_SIZE：保存长度、数量或容量限制。
const WDF_FILEOBJECT_CONFIG_SIZE: u32 = size_of::<WDF_FILEOBJECT_CONFIG>() as u32;
// 常量或全局状态 WDF_PNPPOWER_EVENT_CALLBACKS_SIZE：保存长度、数量或容量限制。
const WDF_PNPPOWER_EVENT_CALLBACKS_SIZE: u32 = size_of::<WDF_PNPPOWER_EVENT_CALLBACKS>() as u32;
// 常量或全局状态 STATUS_DEVICE_REMOVED：设备已移除时用于唤醒挂起串口请求的 NTSTATUS。
const STATUS_DEVICE_REMOVED: NTSTATUS = 0xC000_02B6u32 as NTSTATUS;

#[repr(C)]
#[derive(Clone, Copy)]
/// 唯一标识动态子列表中的一个虚拟端口实例。
// 结构体 ChildIdentification：集中表达该模块中的相关数据和行为。
pub struct ChildIdentification {
    pub header: WDF_CHILD_IDENTIFICATION_DESCRIPTION_HEADER,
    pub port: u16,
    pub reserved: u16,
    pub instance_id: u64,
}

impl ChildIdentification {
    /// 构造端口号与实例标识组成的子设备描述。
    // 函数 new：构造并返回默认状态。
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

// 函数 evt_child_create：封装对应处理步骤，并集中管理其状态与错误边界。
pub unsafe extern "C" fn evt_child_create(
    _list: WDFCHILDLIST,
    description: *mut WDF_CHILD_IDENTIFICATION_DESCRIPTION_HEADER,
    child_init: *mut WDFDEVICE_INIT,
) -> NTSTATUS {
    crate::record_bus_diagnostic("ComToolChildStage", 1);
    if description.is_null() || child_init.is_null() {
        crate::record_bus_diagnostic("ComToolChildStatus", STATUS_INVALID_PARAMETER as u32);
        return STATUS_INVALID_PARAMETER;
    }
    // 局部变量 description：保存当前处理步骤所需的中间值。
    let description = unsafe { &*description.cast::<ChildIdentification>() };
    // 局部变量 device_id_buffer：保存当前处理的二进制数据或缓冲区。
    let device_id_buffer = com_support::wide_null(r"COMVIRTUAL\PORT");
    // 局部变量 device_id：保存当前对象的编号、位置或唯一标识。
    let mut device_id = com_support::unicode_string(&device_id_buffer);
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfPdoInitAssignDeviceID, child_init, &mut device_id)
    };
    if !nt_success(status) {
        record_child_failure(2, status);
        return status;
    }
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfPdoInitAddHardwareID, child_init, &mut device_id)
    };
    if !nt_success(status) {
        record_child_failure(3, status);
        return status;
    }

    // 局部变量 instance_buffer：保存当前处理的二进制数据或缓冲区。
    let mut instance_buffer = [0u16; 64];
    // 局部变量 formatted_port：保存当前对象的编号、位置或唯一标识。
    let formatted_port = com_abi::virtual_port::format_port_number(description.port);
    for (target, source) in instance_buffer.iter_mut().zip(formatted_port) {
        *target = source;
    }
    // 局部变量 instance_id：保存当前对象的编号、位置或唯一标识。
    let mut instance_id = com_support::unicode_string(&instance_buffer);
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfPdoInitAssignInstanceID, child_init, &mut instance_id,)
    };
    if !nt_success(status) {
        record_child_failure(4, status);
        return status;
    }

    // 局部变量 text_buffer：保存当前处理的二进制数据或缓冲区。
    let mut text_buffer = [0u16; 64];
    // 局部变量 formatted_port：保存当前对象的编号、位置或唯一标识。
    let formatted_port = com_abi::virtual_port::format_port_number(description.port);
    for (target, source) in text_buffer.iter_mut().zip(formatted_port) {
        *target = source;
    }
    // 局部变量 device_text：保存名称、路径或文本配置值。
    let mut device_text = com_support::unicode_string(&text_buffer);
    // 局部变量 location_buffer：保存当前处理的二进制数据或缓冲区。
    let location_buffer = com_support::wide_null("com-tool bus");
    // 局部变量 location：保存当前处理步骤所需的中间值。
    let mut location = com_support::unicode_string(&location_buffer);
    // 局部变量 status：保存操作返回的状态码或结果。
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
        record_child_failure(5, status);
        return status;
    }
    unsafe { call_unsafe_wdf_function_binding!(WdfPdoInitSetDefaultLocale, child_init, 0x0409) };

    // 在 PnP 创建 DevNode 后、Ports 类安装器(msports.dll)运行 DIF_INSTALLDEVICE 前预写 PortName，
    // 让 msports.dll 直接采用指定端口号并生成对应的 FriendlyName，避免自动分配其他 COM 号。
    let mut pnp_minors = [
        IRP_MN_QUERY_DEVICE_TEXT as u8,
        IRP_MN_QUERY_BUS_INFORMATION as u8,
        IRP_MN_QUERY_RESOURCES as u8,
        IRP_MN_QUERY_RESOURCE_REQUIREMENTS as u8,
    ];
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitAssignWdmIrpPreprocessCallback,
            child_init,
            Some(evt_child_pnp_preprocess),
            IRP_MJ_PNP as u8,
            pnp_minors.as_mut_ptr(),
            pnp_minors.len() as u32,
        )
    };
    if !nt_success(status) {
        record_child_failure(55, status);
        return status;
    }

    // 注册自管理 I/O 冲刷回调，在设备被移除或意外移除时立刻结束所有挂起的读写和等待请求。
    let mut pnp_callbacks = WDF_PNPPOWER_EVENT_CALLBACKS {
        Size: WDF_PNPPOWER_EVENT_CALLBACKS_SIZE,
        EvtDeviceSelfManagedIoFlush: Some(evt_child_self_managed_io_flush),
        ..WDF_PNPPOWER_EVENT_CALLBACKS::default()
    };
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetPnpPowerEventCallbacks,
            child_init,
            &mut pnp_callbacks,
        );
    }

    // 局部变量 file_config：保存当前请求、上下文或配置状态。
    let mut file_config = WDF_FILEOBJECT_CONFIG {
        Size: WDF_FILEOBJECT_CONFIG_SIZE,
        EvtDeviceFileCreate: Some(evt_child_file_create),
        EvtFileClose: Some(evt_child_file_close),
        EvtFileCleanup: Some(evt_child_file_cleanup),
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

    // 局部变量 attributes：保存当前处理步骤所需的中间值。
    let mut attributes = ObjectAttributes::new(context_type_info!(ChildContext));
    attributes.evt_cleanup_callback = Some(evt_child_cleanup);
    // 局部变量 device：保存对应的系统资源或同步对象句柄。
    let mut device: WDFDEVICE = null_mut();
    // 局部变量 init：保存当前处理步骤所需的中间值。
    let mut init = child_init;
    // 局部变量 status：保存操作返回的状态码或结果。
    if !com_monitor::lifetime::acquire() {
        return wdk_sys::STATUS_DELETE_PENDING;
    }
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceCreate,
            &mut init,
            attributes.as_wdf(),
            &mut device,
        )
    };
    if !nt_success(status) {
        unsafe { com_monitor::lifetime::release() };
        record_child_failure(6, status);
        return status;
    }

    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe { initialize_context(device, description.port, description.instance_id) };
    if !nt_success(status) {
        record_child_failure(7, status);
        return status;
    }
    // 使用全局唯一的实例 ID（COMVIRTUAL\PORT\COMn）并静默安装，保证设备实例路径固定可复用。
    let mut pnp_caps = WDF_DEVICE_PNP_CAPABILITIES {
        Size: size_of::<WDF_DEVICE_PNP_CAPABILITIES>() as u32,
        LockSupported: _WDF_TRI_STATE::WdfUseDefault,
        EjectSupported: _WDF_TRI_STATE::WdfUseDefault,
        Removable: _WDF_TRI_STATE::WdfUseDefault,
        DockDevice: _WDF_TRI_STATE::WdfUseDefault,
        UniqueID: _WDF_TRI_STATE::WdfTrue,
        SilentInstall: _WDF_TRI_STATE::WdfTrue,
        SurpriseRemovalOK: _WDF_TRI_STATE::WdfUseDefault,
        HardwareDisabled: _WDF_TRI_STATE::WdfUseDefault,
        NoDisplayInUI: _WDF_TRI_STATE::WdfUseDefault,
        Address: u32::MAX,
        UINumber: u32::MAX,
    };
    unsafe {
        call_unsafe_wdf_function_binding!(WdfDeviceSetPnpCapabilities, device, &mut pnp_caps);
    }
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = create_queues(device);
    if !nt_success(status) {
        record_child_failure(8, status);
        return status;
    }
    unsafe {
        crate::registry::PORTS.attach_child(description.port, description.instance_id, device)
    };
    println!(
        "[com-tool/virtual] child COM{} instance {} created",
        description.port, description.instance_id
    );
    crate::record_bus_diagnostic("ComToolChildStage", 9);
    crate::record_bus_diagnostic("ComToolChildStatus", STATUS_SUCCESS as u32);
    STATUS_SUCCESS
}

/// 把子设备创建失败阶段和 NTSTATUS 写入驱动诊断键。
// 函数 record_child_failure：封装对应处理步骤，并集中管理其状态与错误边界。
fn record_child_failure(stage: u32, status: NTSTATUS) {
    crate::record_bus_diagnostic("ComToolChildStage", stage);
    crate::record_bus_diagnostic("ComToolChildStatus", status as u32);
}

/// 拦截子 PDO 的早期 PnP 查询 IRP，在类安装器运行前向硬件键预写 `PortName`。
// 函数 evt_child_pnp_preprocess：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe extern "C" fn evt_child_pnp_preprocess(device: WDFDEVICE, irp: PIRP) -> NTSTATUS {
    if !device.is_null() && !irp.is_null() {
        let irql = unsafe { wdk_sys::ntddk::KeGetCurrentIrql() };
        if irql == PASSIVE_LEVEL as u8 {
            let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
            let port = unsafe { (*context).port };
            if port != 0 && unsafe { (*context).port_name_seeded.load(Ordering::Acquire) } == 0 {
                let stack = unsafe {
                    (*irp)
                        .Tail
                        .Overlay
                        .__bindgen_anon_2
                        .__bindgen_anon_1
                        .CurrentStackLocation
                };
                let minor = if stack.is_null() {
                    0xFF
                } else {
                    unsafe { (*stack).MinorFunction }
                };
                let status = unsafe { seed_pdo_port_name(device, port) };
                crate::record_bus_diagnostic("ComToolPdoPortNameMinor", minor as u32);
                crate::record_bus_diagnostic("ComToolPdoPortNameStatus", status as u32);
                if nt_success(status) {
                    unsafe { (*context).port_name_seeded.store(1, Ordering::Release) };
                }
            }
        }
        unsafe { io_skip_current_irp_stack_location(irp) };
    }
    unsafe { call_unsafe_wdf_function_binding!(WdfDeviceWdmDispatchPreprocessedIrp, device, irp) }
}

/// 等价于 WDM 宏 `IoSkipCurrentIrpStackLocation`，把未截留的 IRP 交还 KMDF 默认分发。
// 函数 io_skip_current_irp_stack_location：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn io_skip_current_irp_stack_location(irp: PIRP) {
    unsafe {
        (*irp).CurrentLocation += 1;
        (*irp)
            .Tail
            .Overlay
            .__bindgen_anon_2
            .__bindgen_anon_1
            .CurrentStackLocation = (*irp)
            .Tail
            .Overlay
            .__bindgen_anon_2
            .__bindgen_anon_1
            .CurrentStackLocation
            .add(1);
    }
}

/// 向子 PDO 对应的 `Device Parameters` 键写入指定 `PortName`。
// 函数 seed_pdo_port_name：编码或写入目标数据结构。
unsafe fn seed_pdo_port_name(device: WDFDEVICE, port: u16) -> NTSTATUS {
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
    let value_buffer = com_support::wide_null("PortName");
    let mut value_name = com_support::unicode_string(&value_buffer);
    let port_name = com_abi::virtual_port::format_port_number(port);
    let mut value = com_support::unicode_string(&port_name);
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

/// 标记子 PDO 进入移除状态并立即以 `STATUS_DEVICE_REMOVED` 结束所有挂起请求。
// 函数 abort_for_removal：取消端口挂起请求，避免占用句柄卡死在 Removing 状态。
pub unsafe fn abort_for_removal(device: WDFDEVICE) {
    if device.is_null() {
        return;
    }
    let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
    unsafe {
        (*context).removed.store(1, Ordering::SeqCst);
        crate::outbound::OUTBOUND.clear_port((*context).port);
        drain_all_pending(context, STATUS_DEVICE_REMOVED);
    }
}

// 函数 evt_child_self_managed_io_flush：设备移除/意外移除时冲刷全部挂起队列。
extern "C" fn evt_child_self_managed_io_flush(device: WDFDEVICE) {
    unsafe { abort_for_removal(device) };
}

// 函数 evt_child_file_create：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_child_file_create(device: WDFDEVICE, request: WDFREQUEST, _file: WDFFILEOBJECT) {
    unsafe {
        // 局部变量 context：保存名称、路径或文本配置值。
        let context = crate::get_child_context(device as WDFOBJECT);
        if is_removed(context) {
            complete(request, STATUS_DEVICE_REMOVED, 0);
            return;
        }
        crate::registry::PORTS.set_open((*context).port, true);
    }
    complete(request, STATUS_SUCCESS, 0);
}

// 函数 evt_child_file_cleanup：句柄关闭阶段立即取消该文件对象的全部挂起请求，防止 CloseHandle 阻塞。
extern "C" fn evt_child_file_cleanup(file: WDFFILEOBJECT) {
    if file.is_null() {
        return;
    }
    unsafe {
        let device = call_unsafe_wdf_function_binding!(WdfFileObjectGetDevice, file);
        let context = crate::get_child_context(device as WDFOBJECT);
        crate::registry::PORTS.set_open((*context).port, false);
        drain_file_pending(context, file, STATUS_CANCELLED);
        purge(
            context,
            SERIAL_PURGE_TXABORT
                | SERIAL_PURGE_RXABORT
                | SERIAL_PURGE_TXCLEAR
                | SERIAL_PURGE_RXCLEAR,
        );
    }
}

// 函数 evt_child_file_close：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_child_file_close(file: WDFFILEOBJECT) {
    if file.is_null() {
        return;
    }
    unsafe {
        // 局部变量 device：保存对应的系统资源或同步对象句柄。
        let device = call_unsafe_wdf_function_binding!(WdfFileObjectGetDevice, file);
        // 局部变量 context：保存名称、路径或文本配置值。
        let context = crate::get_child_context(device as WDFOBJECT);
        crate::registry::PORTS.set_open((*context).port, false);
        drain_file_pending(context, file, STATUS_CANCELLED);
        purge(
            context,
            SERIAL_PURGE_TXABORT
                | SERIAL_PURGE_RXABORT
                | SERIAL_PURGE_TXCLEAR
                | SERIAL_PURGE_RXCLEAR,
        );
    }
}

/// 初始化子设备 context、接收缓冲区和默认串口参数。
// 函数 initialize_context：初始化所需资源和运行状态。
unsafe fn initialize_context(device: WDFDEVICE, port: u16, instance_id: u64) -> NTSTATUS {
    // 局部变量 memory：保存当前处理步骤所需的中间值。
    let mut memory: WDFMEMORY = null_mut();
    // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
    let mut buffer: PVOID = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 lock：保存对应的系统资源或同步对象句柄。
    let mut lock: WDFSPINLOCK = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfSpinLockCreate, WDF_NO_OBJECT_ATTRIBUTES, &mut lock,)
    };
    if !nt_success(status) {
        return status;
    }
    // 局部变量 context：保存名称、路径或文本配置值。
    let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
    unsafe {
        (*context).port = port;
        (*context).port_name_seeded = AtomicU8::new(0);
        (*context).removed = AtomicU8::new(0);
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

/// 创建子设备的读、写和串口控制队列。
// 函数 create_queues：创建并配置对应对象或设备资源。
fn create_queues(device: WDFDEVICE) -> NTSTATUS {
    // 局部变量 read_config：保存当前请求、上下文或配置状态。
    let mut read_config = WDF_IO_QUEUE_CONFIG {
        Size: WDF_IO_QUEUE_CONFIG_SIZE,
        DispatchType: _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchManual,
        PowerManaged: _WDF_TRI_STATE::WdfFalse,
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    // 局部变量 pending_reads：保存当前处理步骤所需的中间值。
    let mut pending_reads: WDFQUEUE = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 wait_config：保存当前请求、上下文或配置状态。
    let mut wait_config = read_config;
    // 局部变量 pending_writes：保存当前处理步骤所需的中间值。
    let mut pending_writes: WDFQUEUE = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 pending_waits：保存当前处理步骤所需的中间值。
    let mut pending_waits: WDFQUEUE = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
        // 局部变量 context：保存名称、路径或文本配置值。
        let context = crate::get_child_context(device as WDFOBJECT);
        (*context).pending_reads = pending_reads;
        (*context).pending_writes = pending_writes;
        (*context).pending_waits = pending_waits;
    }

    // 局部变量 config：保存当前请求、上下文或配置状态。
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

// 函数 evt_serial_write：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_serial_write(queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    unsafe {
        // 局部变量 device：保存对应的系统资源或同步对象句柄。
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        // 局部变量 context：保存名称、路径或文本配置值。
        let context = crate::get_child_context(device as WDFOBJECT);
        if is_removed(context) {
            complete(request, STATUS_DEVICE_REMOVED, 0);
            return;
        }
        // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
        let mut buffer: PVOID = null_mut();
        // 局部变量 status：保存操作返回的状态码或结果。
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
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = crate::outbound::OUTBOUND.push((*context).port, buffer.cast(), length);
        if nt_success(status) {
            complete(request, STATUS_SUCCESS, length);
            crate::control::complete_pending_reads();
        } else if status == STATUS_DEVICE_BUSY {
            forward_pending_or_fail_removed(context, (*context).pending_writes, request);
        } else {
            complete(request, status, 0);
        }
    }
}

// 函数 evt_serial_read：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_serial_read(queue: WDFQUEUE, request: WDFREQUEST, length: usize) {
    unsafe {
        // 局部变量 device：保存对应的系统资源或同步对象句柄。
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        // 局部变量 context：保存名称、路径或文本配置值。
        let context = crate::get_child_context(device as WDFOBJECT);
        if is_removed(context) {
            complete(request, STATUS_DEVICE_REMOVED, 0);
            return;
        }
        match complete_one_read(context, request, length) {
            STATUS_NO_MORE_ENTRIES => {
                // 局部变量 timeouts：保存当前处理步骤所需的中间值。
                let timeouts = (*context).settings.timeouts;
                if timeouts.read_interval_timeout == u32::MAX
                    && timeouts.read_total_timeout_multiplier == 0
                    && timeouts.read_total_timeout_constant == 0
                {
                    complete(request, STATUS_SUCCESS, 0);
                    return;
                }
                forward_pending_or_fail_removed(context, (*context).pending_reads, request);
            }
            status if !nt_success(status) => complete(request, status, 0),
            _ => crate::control::complete_pending_writes(),
        }
    }
}

/// 尝试用接收环中的数据完成一个挂起读取请求。
// 函数 complete_one_read：完成挂起操作并回传状态和结果长度。
unsafe fn complete_one_read(
    context: *mut ChildContext,
    request: WDFREQUEST,
    length: usize,
) -> NTSTATUS {
    if length == 0 {
        complete(request, STATUS_SUCCESS, 0);
        return STATUS_SUCCESS;
    }
    // 局部变量 output：保存当前处理的二进制数据或缓冲区。
    let mut output: PVOID = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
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
    // 局部变量 available：保存当前处理步骤所需的中间值。
    let available = unsafe { (*context).rx_count };
    if available == 0 {
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock) };
        return STATUS_NO_MORE_ENTRIES;
    }
    // 局部变量 count：保存长度、数量或容量限制。
    let count = min(length, available);
    for index in 0..count {
        // 局部变量 source：保存当前处理步骤所需的中间值。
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

/// 遍历全部端口并重试挂起的串口写请求。
// 函数 complete_pending_writes_all：完成挂起操作并回传状态和结果长度。
pub unsafe fn complete_pending_writes_all() {
    for port in 1..=com_abi::virtual_port::MAX_PORTS as u16 {
        if let Some(device) = unsafe { crate::registry::PORTS.child(port) } {
            // 局部变量 context：保存名称、路径或文本配置值。
            let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
            unsafe { complete_pending_writes(context) };
        }
    }
}

/// 为发送队列已经清空的端口触发 TXEMPTY 等待事件。
// 函数 signal_tx_empty_ports：封装对应处理步骤，并集中管理其状态与错误边界。
pub unsafe fn signal_tx_empty_ports() {
    for port in 1..=com_abi::virtual_port::MAX_PORTS as u16 {
        if unsafe { crate::outbound::OUTBOUND.queued_for_port(port) } != 0 {
            continue;
        }
        if let Some(device) = unsafe { crate::registry::PORTS.child(port) } {
            // 局部变量 context：保存名称、路径或文本配置值。
            let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
            unsafe { signal_wait_event(context, SERIAL_EV_TXEMPTY) };
        }
    }
}

/// 重试指定端口控制器侧尚未消费的写请求。
// 函数 complete_pending_writes：完成挂起操作并回传状态和结果长度。
unsafe fn complete_pending_writes(context: *mut ChildContext) {
    loop {
        // 局部变量 request：保存当前请求、上下文或配置状态。
        let mut request: WDFREQUEST = null_mut();
        // 局部变量 status：保存操作返回的状态码或结果。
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
        // 局部变量 input：保存当前处理的二进制数据或缓冲区。
        let mut input: PVOID = null_mut();
        // 局部变量 length：保存长度、数量或容量限制。
        let mut length = 0usize;
        // 局部变量 status：保存操作返回的状态码或结果。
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
        // 局部变量 status：保存操作返回的状态码或结果。
        let status =
            unsafe { crate::outbound::OUTBOUND.push((*context).port, input.cast(), length) };
        if status == STATUS_DEVICE_BUSY {
            unsafe {
                forward_pending_or_fail_removed(context, (*context).pending_writes, request);
            }
            break;
        }
        complete(request, status, if nt_success(status) { length } else { 0 });
        if nt_success(status) {
            unsafe { crate::control::complete_pending_reads() };
        }
    }
}

/// 把控制端载荷注入指定虚拟串口的接收环。
// 函数 inject：封装对应处理步骤，并集中管理其状态与错误边界。
pub unsafe fn inject(device: WDFDEVICE, payload: *const u8, length: usize) -> NTSTATUS {
    // 局部变量 context：保存名称、路径或文本配置值。
    let context = unsafe { crate::get_child_context(device as WDFOBJECT) };
    unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*context).rx_lock) };
    // 局部变量 free：保存当前处理步骤所需的中间值。
    let free = PORT_RX_CAPACITY - unsafe { (*context).rx_count };
    if length > free {
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock) };
        return STATUS_DEVICE_BUSY;
    }
    for index in 0..length {
        // 局部变量 destination：保存当前处理步骤所需的中间值。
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

/// 在新数据注入后完成当前端口能够满足的挂起读取。
// 函数 complete_pending_reads：完成挂起操作并回传状态和结果长度。
unsafe fn complete_pending_reads(context: *mut ChildContext) {
    loop {
        // 局部变量 request：保存当前请求、上下文或配置状态。
        let mut request: WDFREQUEST = null_mut();
        // 局部变量 status：保存操作返回的状态码或结果。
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
        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        let mut output: PVOID = null_mut();
        // 局部变量 length：保存长度、数量或容量限制。
        let mut length = 0usize;
        // 局部变量 status：保存操作返回的状态码或结果。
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
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe { complete_one_read(context, request, length) };
        if status == STATUS_NO_MORE_ENTRIES {
            unsafe {
                forward_pending_or_fail_removed(context, (*context).pending_reads, request);
            }
            break;
        }
    }
}

// 函数 evt_serial_ioctl：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_serial_ioctl(
    queue: WDFQUEUE,
    request: WDFREQUEST,
    output_size: usize,
    _input_size: usize,
    code: u32,
) {
    unsafe {
        // 局部变量 device：保存对应的系统资源或同步对象句柄。
        let device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
        // 局部变量 context：保存名称、路径或文本配置值。
        let context = crate::get_child_context(device as WDFOBJECT);
        match code {
            com_abi::virtual_port::IOCTL_INTERNAL_PORT_READY => {
                crate::registry::PORTS.mark_ready((*context).port, (*context).instance_id);
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_SET_BAUD_RATE => {
                set_value::<SerialBaudRate>(request, &mut (*context).settings.baud)
            }
            IOCTL_SERIAL_GET_BAUD_RATE => get_value(request, (*context).settings.baud),
            IOCTL_SERIAL_SET_LINE_CONTROL => {
                set_value::<SerialLineControl>(request, &mut (*context).settings.line)
            }
            IOCTL_SERIAL_GET_LINE_CONTROL => get_value(request, (*context).settings.line),
            IOCTL_SERIAL_SET_TIMEOUTS => {
                set_value::<SerialTimeouts>(request, &mut (*context).settings.timeouts)
            }
            IOCTL_SERIAL_GET_TIMEOUTS => get_value(request, (*context).settings.timeouts),
            IOCTL_SERIAL_SET_CHARS => {
                set_value::<SerialChars>(request, &mut (*context).settings.chars)
            }
            IOCTL_SERIAL_GET_CHARS => get_value(request, (*context).settings.chars),
            IOCTL_SERIAL_SET_HANDFLOW => {
                set_value::<SerialHandflow>(request, &mut (*context).settings.handflow)
            }
            IOCTL_SERIAL_GET_HANDFLOW => get_value(request, (*context).settings.handflow),
            IOCTL_SERIAL_SET_WAIT_MASK => {
                // 局部变量 mask：保存当前处理步骤所需的中间值。
                let mut mask = 0u32;
                if copy_input(request, &mut mask) {
                    (*context).settings.wait_mask = mask;
                    complete_wait_with(context, 0);
                    complete(request, STATUS_SUCCESS, 0);
                }
            }
            IOCTL_SERIAL_GET_WAIT_MASK => get_value(request, (*context).settings.wait_mask),
            IOCTL_SERIAL_WAIT_ON_MASK => {
                if is_removed(context) {
                    complete(request, STATUS_DEVICE_REMOVED, 0);
                } else if output_size < size_of::<u32>() {
                    complete(request, STATUS_BUFFER_TOO_SMALL, 0);
                } else {
                    forward_pending_or_fail_removed(context, (*context).pending_waits, request);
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
            IOCTL_SERIAL_GET_DTRRTS => get_value(request, (*context).settings.dtr_rts),
            IOCTL_SERIAL_SET_BREAK_ON => {
                (*context).settings.break_on = 1;
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_SET_BREAK_OFF => {
                (*context).settings.break_on = 0;
                complete(request, STATUS_SUCCESS, 0);
            }
            IOCTL_SERIAL_GET_MODEMSTATUS => {
                // 局部变量 modem：保存当前处理步骤所需的中间值。
                let modem = SERIAL_MSR_CTS | SERIAL_MSR_DSR | SERIAL_MSR_DCD;
                get_value(request, modem);
            }
            IOCTL_SERIAL_GET_COMMSTATUS => {
                // 局部变量 status：保存操作返回的状态码或结果。
                let status = SerialStatus {
                    amount_in_in_queue: rx_count(context),
                    amount_in_out_queue: crate::outbound::OUTBOUND.queued_for_port((*context).port),
                    ..SerialStatus::default()
                };
                get_value(request, status);
            }
            IOCTL_SERIAL_GET_PROPERTIES => {
                // 局部变量 properties：保存当前处理步骤所需的中间值。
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
                get_value(request, properties);
            }
            IOCTL_SERIAL_PURGE => {
                // 局部变量 mask：保存当前处理步骤所需的中间值。
                let mut mask = 0u32;
                if copy_input(request, &mut mask) {
                    // 局部变量 valid：保存当前对象的编号、位置或唯一标识。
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
                // 局部变量 ch：保存当前处理步骤所需的中间值。
                let mut ch = 0u8;
                if copy_input(request, &mut ch) {
                    // 局部变量 status：保存操作返回的状态码或结果。
                    let status = crate::outbound::OUTBOUND.push((*context).port, &ch, 1);
                    complete(request, status, usize::from(nt_success(status)));
                    if nt_success(status) {
                        crate::control::complete_pending_reads();
                    }
                }
            }
            IOCTL_SERIAL_SET_QUEUE_SIZE => {
                // 局部变量 requested：保存当前处理步骤所需的中间值。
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

/// 从请求输入缓冲区读取值并保存到串口设置字段。
// 函数 set_value：更新对应配置或运行状态。
unsafe fn set_value<T: Copy>(request: WDFREQUEST, target: &mut T) {
    // SAFETY: The callback owns a live request for the duration of this call.
    // 局部变量 request：保存当前请求、上下文或配置状态。
    let request = unsafe { Request::from_raw(request) };
    match request.input() {
        Ok(value) => {
            *target = value;
            request.complete(Ok(0));
        }
        Err(status) => request.complete(Err(status)),
    }
}

/// 把串口设置值返回给查询请求。
// 函数 get_value：查询并返回对应状态或标识值。
unsafe fn get_value<T: Copy>(request: WDFREQUEST, value: T) {
    // SAFETY: The callback owns a live request for the duration of this call.
    // 局部变量 request：保存当前请求、上下文或配置状态。
    let request = unsafe { Request::from_raw(request) };
    request.complete(request.write(value));
}

/// 校验并复制一个定长串口输入结构。
// 函数 copy_input：复制或组合数据并生成完整结果。
unsafe fn copy_input<T: Copy>(request: WDFREQUEST, target: &mut T) -> bool {
    // SAFETY: The callback owns a live request for the duration of this call.
    // 局部变量 request：保存当前请求、上下文或配置状态。
    let request = unsafe { Request::from_raw(request) };
    match request.input() {
        Ok(value) => {
            *target = value;
            true
        }
        Err(status) => {
            request.complete(Err(status));
            false
        }
    }
}

/// 根据当前等待掩码触发一个串口事件。
// 函数 signal_wait_event：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn signal_wait_event(context: *mut ChildContext, event: u32) {
    if unsafe { (*context).settings.wait_mask & event } != 0 {
        unsafe { complete_wait_with(context, event) };
    }
}

/// 完成等待掩码请求并写回实际触发事件。
// 函数 complete_wait_with：完成挂起操作并回传状态和结果长度。
unsafe fn complete_wait_with(context: *mut ChildContext, event: u32) {
    // 局部变量 request：保存当前请求、上下文或配置状态。
    let mut request: WDFREQUEST = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfIoQueueRetrieveNextRequest,
            (*context).pending_waits,
            &mut request,
        )
    };
    if nt_success(status) {
        unsafe { get_value(request, event) };
    }
}

/// 按 SERIAL_PURGE 掩码取消请求或清空收发数据。
// 函数 purge：移除指定对象并清理关联状态。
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
        unsafe { drain_queue((*context).pending_reads, STATUS_CANCELLED) };
    }
    if mask & SERIAL_PURGE_TXABORT != 0 {
        unsafe { drain_queue((*context).pending_writes, STATUS_CANCELLED) };
    }
    unsafe { complete_wait_with(context, 0) };
}

/// 返回当前端口接收环中等待用户读取的字节数。
// 函数 rx_count：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn rx_count(context: *mut ChildContext) -> u32 {
    unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*context).rx_lock) };
    // 局部变量 count：保存长度、数量或容量限制。
    let count = unsafe { (*context).rx_count.min(u32::MAX as usize) as u32 };
    unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*context).rx_lock) };
    count
}

// 函数 is_removed：检查子 PDO 是否已进入移除状态。
#[inline]
unsafe fn is_removed(context: *mut ChildContext) -> bool {
    unsafe { (*context).removed.load(Ordering::SeqCst) != 0 }
}

// 函数 forward_pending_or_fail_removed：无竞争地将请求挂入手动队列，若并发移除则立刻完成。
unsafe fn forward_pending_or_fail_removed(
    context: *mut ChildContext,
    queue: WDFQUEUE,
    request: WDFREQUEST,
) {
    if unsafe { is_removed(context) } {
        complete(request, STATUS_DEVICE_REMOVED, 0);
        return;
    }
    let status = unsafe {
        call_unsafe_wdf_function_binding!(WdfRequestForwardToIoQueue, request, queue)
    };
    if !nt_success(status) {
        complete(request, status, 0);
        return;
    }
    if unsafe { is_removed(context) } {
        unsafe { drain_queue(queue, STATUS_DEVICE_REMOVED) };
    }
}

// 函数 drain_all_pending：清空三个手动队列中的全部挂起请求。
unsafe fn drain_all_pending(context: *mut ChildContext, status: NTSTATUS) {
    for queue in unsafe {
        [
            (*context).pending_reads,
            (*context).pending_writes,
            (*context).pending_waits,
        ]
    } {
        unsafe { drain_queue(queue, status) };
    }
}

// 函数 drain_queue：取出指定手动队列中的所有请求并以给定状态完成。
unsafe fn drain_queue(queue: WDFQUEUE, completion_status: NTSTATUS) {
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
        complete(request, completion_status, 0);
    }
}

// 函数 drain_file_pending：取出指定文件对象在三个手动队列中的全部挂起请求并完成。
unsafe fn drain_file_pending(
    context: *mut ChildContext,
    file: WDFFILEOBJECT,
    completion_status: NTSTATUS,
) {
    for queue in unsafe {
        [
            (*context).pending_reads,
            (*context).pending_writes,
            (*context).pending_waits,
        ]
    } {
        if queue.is_null() {
            continue;
        }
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
            complete(request, completion_status, 0);
        }
    }
}

// 函数 evt_child_cleanup：封装对应处理步骤，并集中管理其状态与错误边界。
extern "C" fn evt_child_cleanup(object: WDFOBJECT) {
    unsafe {
        abort_for_removal(object.cast());
        // 局部变量 context：保存名称、路径或文本配置值。
        let context = crate::get_child_context(object);
        crate::registry::PORTS.clear((*context).port, (*context).instance_id);
    }
    unsafe { com_monitor::lifetime::release() };
}



