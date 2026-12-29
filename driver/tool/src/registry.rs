//! 模块职责：维护虚拟端口编号、实例标识、设备句柄和生命周期状态。

use core::cell::UnsafeCell;
use core::ptr::null_mut;

use com_abi::virtual_port::{MAX_PORTS, PortList, PortState, PortStatus};
use wdk_sys::{
    FILE_READ_ATTRIBUTES, NTSTATUS, PDEVICE_OBJECT, PFILE_OBJECT, STATUS_DEVICE_NOT_READY,
    STATUS_INSUFFICIENT_RESOURCES, STATUS_INVALID_PARAMETER, STATUS_NOT_FOUND,
    STATUS_OBJECT_NAME_COLLISION, STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_PATH_NOT_FOUND,
    UNICODE_STRING, WDF_NO_OBJECT_ATTRIBUTES, WDFCHILDLIST, WDFDEVICE, WDFSPINLOCK,
    call_unsafe_wdf_function_binding,
};

#[derive(Clone, Copy)]
/// 一个端口槽位的内部快照；所有读写都必须持有 `RegistryState::lock`。
// 结构体 PortRecord：集中表达该模块中的相关数据和行为。
struct PortRecord {
    /// 区分同一端口号多次创建的单调实例标识。
    instance_id: u64,
    /// 使用 ABI `PortState` 数值保存的生命周期状态。
    state: u8,
    /// 对应功能设备当前是否被用户程序打开。
    is_open: u8,
    /// 端口就绪后关联的 KMDF 子 PDO。
    child: WDFDEVICE,
}

impl PortRecord {
    // 常量或全局状态 EMPTY：保存当前处理步骤所需的中间值。
    const EMPTY: Self = Self {
        instance_id: 0,
        state: PortState::Empty as u8,
        is_open: 0,
        child: null_mut(),
    };
}

/// 由自旋锁保护的全部端口注册表数据。
// 结构体 RegistryState：集中表达该模块中的相关数据和行为。
struct RegistryState {
    /// 序列化端口槽位和子列表访问的 KMDF 自旋锁。
    lock: WDFSPINLOCK,
    /// com-tool 总线使用的动态子设备列表。
    child_list: WDFCHILDLIST,
    /// 分配给下一次创建操作的实例标识。
    next_instance_id: u64,
    /// 以 COM 号为索引；索引 0 保留不用。
    ports: [PortRecord; MAX_PORTS + 1],
}

/// 允许回调并发访问的全局端口注册表。
// 结构体 PortRegistry：集中表达该模块中的相关数据和行为。
pub struct PortRegistry(UnsafeCell<RegistryState>);
// SAFETY：内部可变状态只在 KMDF 自旋锁保护下访问。
unsafe impl Sync for PortRegistry {}

impl PortRegistry {
    /// 构造尚未创建锁和子列表的静态初始值。
    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
    pub const fn uninitialized() -> Self {
        Self(UnsafeCell::new(RegistryState {
            lock: null_mut(),
            child_list: null_mut(),
            next_instance_id: 1,
            ports: [PortRecord::EMPTY; MAX_PORTS + 1],
        }))
    }

    /// 创建保护注册表状态的 KMDF 自旋锁。
    ///
    /// # Safety
    /// 必须在 DriverEntry 成功后、任何并发注册表访问之前调用一次。
    // 函数 initialize：初始化所需资源和运行状态。
    pub unsafe fn initialize(&self) -> NTSTATUS {
        // 局部变量 lock：保存对应的系统资源或同步对象句柄。
        let mut lock: WDFSPINLOCK = null_mut();
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfSpinLockCreate,
                WDF_NO_OBJECT_ATTRIBUTES,
                &mut lock,
            )
        };
        if status >= 0 {
            unsafe { (*self.0.get()).lock = lock };
        }
        status
    }

    /// 保存总线动态子列表句柄。
    // 函数 set_child_list：更新对应配置或运行状态。
    pub unsafe fn set_child_list(&self, list: WDFCHILDLIST) {
        unsafe { self.acquire() };
        unsafe { (*self.0.get()).child_list = list };
        unsafe { self.release() };
    }

    /// 返回当前总线动态子列表句柄。
    // 函数 child_list：封装对应处理步骤，并集中管理其状态与错误边界。
    pub unsafe fn child_list(&self) -> Option<ChildListRef> {
        unsafe { self.acquire() };
        // 局部变量 list：保存当前处理步骤所需的中间值。
        let list = unsafe { (*self.0.get()).child_list };
        // Pin under the same lock used to detach the list during bus cleanup.
        if !list.is_null() {
            unsafe {
                call_unsafe_wdf_function_binding!(
                    WdfObjectReferenceActual, list.cast(), null_mut(), 0, core::ptr::null(),
                )
            };
        }
        unsafe { self.release() };
        (!list.is_null()).then(|| ChildListRef(list))
    }

    /// 预留指定端口；`requested == 0` 时选择第一个空闲端口。
    // 函数 reserve：获取资源所有权并防止并发冲突。
    pub unsafe fn reserve(&self, requested: u16) -> Result<(u16, u64), NTSTATUS> {
        if requested > MAX_PORTS as u16 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        if requested != 0 && unsafe { port_link_in_use(requested) } {
            return Err(STATUS_OBJECT_NAME_COLLISION);
        }
        if requested == 0 {
            for port in 1..=MAX_PORTS as u16 {
                if unsafe { port_link_in_use(port) } {
                    continue;
                }
                if let Some(reserved) = unsafe { self.try_reserve(port) }? {
                    return Ok(reserved);
                }
            }
            return Err(STATUS_INSUFFICIENT_RESOURCES);
        }
        match unsafe { self.try_reserve(requested) }? {
            Some(reserved) => Ok(reserved),
            None => Err(STATUS_OBJECT_NAME_COLLISION),
        }
    }

    /// 在锁内尝试把一个空槽位转换为 Creating。
    // 函数 try_reserve：封装对应处理步骤，并集中管理其状态与错误边界。
    unsafe fn try_reserve(&self, port: u16) -> Result<Option<(u16, u64)>, NTSTATUS> {
        unsafe { self.acquire() };
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.0.get() };
        if state.child_list.is_null() {
            unsafe { self.release() };
            return Err(STATUS_DEVICE_NOT_READY);
        }
        if state.ports[port as usize].state != PortState::Empty as u8 {
            unsafe { self.release() };
            return Ok(None);
        }
        // 局部变量 instance_id：保存当前对象的编号、位置或唯一标识。
        let instance_id = state.next_instance_id;
        state.next_instance_id = state.next_instance_id.saturating_add(1);
        state.ports[port as usize] = PortRecord {
            instance_id,
            state: PortState::Creating as u8,
            is_open: 0,
            child: null_mut(),
        };
        unsafe { self.release() };
        Ok(Some((port, instance_id)))
    }

    /// 将枚举完成的子 PDO 绑定到对应实例。
    // 函数 attach_child：封装对应处理步骤，并集中管理其状态与错误边界。
    pub unsafe fn attach_child(&self, port: u16, instance_id: u64, child: WDFDEVICE) {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return;
        }
        unsafe { self.acquire() };
        // 局部变量 record：保存当前处理的二进制数据或缓冲区。
        let record = unsafe { &mut (*self.0.get()).ports[port as usize] };
        if record.instance_id == instance_id {
            record.child = child;
        }
        unsafe { self.release() };
    }

    /// 仅在实例仍匹配且 PDO 已绑定时把端口标记为就绪。
    // 函数 mark_ready：更新对应配置或运行状态。
    pub unsafe fn mark_ready(&self, port: u16, instance_id: u64) {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return;
        }
        unsafe { self.acquire() };
        // 局部变量 record：保存当前处理的二进制数据或缓冲区。
        let record = unsafe { &mut (*self.0.get()).ports[port as usize] };
        if record.instance_id == instance_id && !record.child.is_null() {
            record.state = PortState::Ready as u8;
        }
        unsafe { self.release() };
    }

    /// 把端口切换为 Removing，并返回本次实例标识及受引用保护的子 PDO。
    pub unsafe fn begin_remove(&self, port: u16) -> Result<(u64, Option<ChildDeviceRef>), NTSTATUS> {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        unsafe { self.acquire() };
        let record = unsafe { &mut (*self.0.get()).ports[port as usize] };
        if record.state == PortState::Empty as u8 {
            unsafe { self.release() };
            return Err(STATUS_NOT_FOUND);
        }
        record.state = PortState::Removing as u8;
        let instance_id = record.instance_id;
        let child = unsafe { reference_child(record.child) };
        unsafe { self.release() };
        Ok((instance_id, child))
    }

    /// 原子选取下一个尚未处于 Removing 的虚拟端口并切换为 Removing，用于批量清空全部虚拟串口。
    pub unsafe fn begin_remove_next(&self) -> Option<(u16, u64, Option<ChildDeviceRef>)> {
        unsafe { self.acquire() };
        let ports = unsafe { &mut (*self.0.get()).ports };
        for port in 1..=MAX_PORTS as u16 {
            let record = &mut ports[port as usize];
            if record.state != PortState::Empty as u8 && record.state != PortState::Removing as u8 {
                record.state = PortState::Removing as u8;
                let instance_id = record.instance_id;
                let child = unsafe { reference_child(record.child) };
                unsafe { self.release() };
                return Some((port, instance_id, child));
            }
        }
        unsafe { self.release() };
        None
    }

    /// 清空仍属于指定实例的槽位，避免旧移除回调误删新实例。
    // 函数 clear：移除指定对象并清理关联状态。
    pub unsafe fn clear(&self, port: u16, instance_id: u64) {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return;
        }
        unsafe { self.acquire() };
        // 局部变量 record：保存当前处理的二进制数据或缓冲区。
        let record = unsafe { &mut (*self.0.get()).ports[port as usize] };
        if record.instance_id == instance_id {
            *record = PortRecord::EMPTY;
        }
        unsafe { self.release() };
    }

    /// 返回就绪端口的子 PDO；其他生命周期状态视为不可用。
    // 函数 child：封装对应处理步骤，并集中管理其状态与错误边界。
    pub unsafe fn child(&self, port: u16) -> Option<WDFDEVICE> {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return None;
        }
        unsafe { self.acquire() };
        // 局部变量 record：保存当前处理的二进制数据或缓冲区。
        let record = unsafe { (*self.0.get()).ports[port as usize] };
        unsafe { self.release() };
        (record.state == PortState::Ready as u8 && !record.child.is_null()).then_some(record.child)
    }

    /// 更新端口是否正被串口应用打开。
    // 函数 set_open：更新对应配置或运行状态。
    pub unsafe fn set_open(&self, port: u16, open: bool) {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return;
        }
        unsafe { self.acquire() };
        unsafe { (*self.0.get()).ports[port as usize].is_open = u8::from(open) };
        unsafe { self.release() };
    }

    /// 查询指定实例的状态；实例已更替时返回 Empty。
    // 函数 state_for_instance：封装对应处理步骤，并集中管理其状态与错误边界。
    pub unsafe fn state_for_instance(&self, port: u16, instance_id: u64) -> u8 {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return PortState::Empty as u8;
        }
        unsafe { self.acquire() };
        // 局部变量 record：保存当前处理的二进制数据或缓冲区。
        let record = unsafe { (*self.0.get()).ports[port as usize] };
        unsafe { self.release() };
        if record.instance_id == instance_id {
            record.state
        } else {
            PortState::Empty as u8
        }
    }

    /// 把所有非空槽位复制为稳定 ABI 列表。
    // 函数 query：查询并返回对应状态或标识值。
    pub unsafe fn query(&self, output: &mut PortList) {
        unsafe { self.acquire() };
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &*self.0.get() };
        for port in 1..=MAX_PORTS {
            // 局部变量 record：保存当前处理的二进制数据或缓冲区。
            let record = state.ports[port];
            if record.state == PortState::Empty as u8 {
                continue;
            }
            // 局部变量 slot：保存当前处理步骤所需的中间值。
            let slot = output.count as usize;
            output.ports[slot] = PortStatus {
                port: port as u16,
                state: record.state,
                is_open: record.is_open,
                rx_queued: 0,
                tx_queued: 0,
                instance_id: record.instance_id,
            };
            output.count += 1;
        }
        unsafe { self.release() };
    }

    /// 获取注册表自旋锁。
    // 函数 acquire：获取资源所有权并防止并发冲突。
    unsafe fn acquire(&self) {
        // 局部变量 lock：保存对应的系统资源或同步对象句柄。
        let lock = unsafe { (*self.0.get()).lock };
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, lock) };
    }

    /// 释放注册表自旋锁。
    // 函数 release：释放持有的句柄、内存或同步资源。
    unsafe fn release(&self) {
        // 局部变量 lock：保存对应的系统资源或同步对象句柄。
        let lock = unsafe { (*self.0.get()).lock };
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, lock) };
    }
}

/// 驱动生命周期内唯一的虚拟端口注册表。
// 常量或全局状态 PORTS：保存当前处理步骤所需的中间值。
pub static PORTS: PortRegistry = PortRegistry::uninitialized();

/// 通过对象管理器探测 `\DosDevices\COMn` 是否已被其他设备占用。
// 函数 port_link_in_use：封装对应处理步骤，并集中管理其状态与错误边界。
unsafe fn port_link_in_use(port: u16) -> bool {
    // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
    let mut buffer = [0u16; 32];
    // 局部变量 prefix：保存当前处理步骤所需的中间值。
    let prefix = r"\DosDevices\";
    for (index, ch) in prefix.encode_utf16().enumerate() {
        buffer[index] = ch;
    }
    // 局部变量 cursor：保存当前处理步骤所需的中间值。
    let mut cursor = prefix.encode_utf16().count();
    for &ch in &com_abi::virtual_port::format_port_number(port) {
        if ch == 0 {
            break;
        }
        buffer[cursor] = ch;
        cursor += 1;
    }
    // 局部变量 name：保存名称、路径或文本配置值。
    let mut name = UNICODE_STRING {
        Length: (cursor * 2) as u16,
        MaximumLength: (buffer.len() * 2) as u16,
        Buffer: buffer.as_mut_ptr(),
    };
    // 局部变量 file：保存当前处理步骤所需的中间值。
    let mut file: PFILE_OBJECT = null_mut();
    // 局部变量 device：保存对应的系统资源或同步对象句柄。
    let mut device: PDEVICE_OBJECT = null_mut();
    // 局部变量 status：保存操作返回的状态码或结果。
    let status = unsafe {
        wdk_sys::ntddk::IoGetDeviceObjectPointer(
            &mut name,
            FILE_READ_ATTRIBUTES,
            &mut file,
            &mut device,
        )
    };
    if status >= 0 {
        if !file.is_null() {
            unsafe { wdk_sys::ntddk::ObfDereferenceObject(file.cast()) };
        }
        true
    } else {
        status != STATUS_OBJECT_NAME_NOT_FOUND && status != STATUS_OBJECT_PATH_NOT_FOUND
    }
}

pub struct ChildListRef(pub WDFCHILDLIST);

impl Drop for ChildListRef {
    fn drop(&mut self) {
        unsafe {
            call_unsafe_wdf_function_binding!(
                WdfObjectDereferenceActual, self.0.cast(), null_mut(), 0, core::ptr::null(),
            )
        };
    }
}

pub struct ChildDeviceRef(pub WDFDEVICE);

impl Drop for ChildDeviceRef {
    fn drop(&mut self) {
        unsafe {
            call_unsafe_wdf_function_binding!(
                WdfObjectDereferenceActual, self.0.cast(), null_mut(), 0, core::ptr::null(),
            )
        };
    }
}

unsafe fn reference_child(child: WDFDEVICE) -> Option<ChildDeviceRef> {
    if child.is_null() {
        return None;
    }
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfObjectReferenceActual, child.cast(), null_mut(), 0, core::ptr::null(),
        )
    };
    Some(ChildDeviceRef(child))
}
