//! 模块职责：实现存放监控事件的非分页环形缓冲区及受监控端口位图。

//! Fixed-slot, nonpaged event ring and monitor configuration.

use core::cell::UnsafeCell;
use core::cmp::{max, min};
use core::mem::size_of;
use core::ptr::{copy_nonoverlapping, null_mut};

use wdk::nt_success;
use wdk_sys::{
    _POOL_TYPE, NTSTATUS, PVOID, STATUS_BUFFER_TOO_SMALL, STATUS_INSUFFICIENT_RESOURCES,
    STATUS_INVALID_PARAMETER, STATUS_NO_MORE_ENTRIES, STATUS_SUCCESS, ULONG,
    WDF_NO_OBJECT_ATTRIBUTES, WDFMEMORY, WDFSPINLOCK, call_unsafe_wdf_function_binding,
};

use com_abi::monitor::{
    Direction, EVENT_FLAG_READER_OVERFLOW, EVENT_FLAG_TRUNCATED, EVENT_MAGIC, EventHeader,
    MAX_MONITORED_PORTS, MAX_PAYLOAD, PortList, PortStatus, format_port_name,
};
use com_driver_support::SpinLockGuard;

// 常量或全局状态 RING_TAG：保存当前处理步骤所需的中间值。
const RING_TAG: ULONG = u32::from_be_bytes(*b"nMCm");
// 常量或全局状态 SLOT_COUNT：保存长度、数量或容量限制。
const SLOT_COUNT: usize = 1024;
// 常量或全局状态 SLOT_SIZE：保存长度、数量或容量限制。
const SLOT_SIZE: usize = align8(size_of::<EventHeader>() + MAX_PAYLOAD);
// 常量或全局状态 RING_SIZE：保存长度、数量或容量限制。
const RING_SIZE: usize = SLOT_COUNT * SLOT_SIZE;

// 结构体 EventRingState：集中表达该模块中的相关数据和行为。
struct EventRingState {
    memory: WDFMEMORY,
    buffer: *mut u8,
    lock: WDFSPINLOCK,
    next_sequence: u64,
    monitored_bits: [u64; 4],
    monitored_count: u32,
    present_counts: [u8; 257],
    events_overwritten: u64,
}

// 结构体 EventRing：集中表达该模块中的相关数据和行为。
pub struct EventRing {
    state: UnsafeCell<EventRingState>,
}

// Every concurrent access to mutable state is serialized by `state.lock`.
unsafe impl Sync for EventRing {}

impl EventRing {
    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
    pub const fn uninitialized() -> Self {
        Self {
            state: UnsafeCell::new(EventRingState {
                memory: null_mut(),
                buffer: null_mut(),
                lock: null_mut(),
                next_sequence: 1,
                monitored_bits: [0; 4],
                monitored_count: 0,
                present_counts: [0; 257],
                events_overwritten: 0,
            }),
        }
    }

    // 函数 initialize：初始化所需资源和运行状态。
    pub unsafe fn initialize(&self) -> NTSTATUS {
        // 局部变量 memory：保存当前处理步骤所需的中间值。
        let mut memory: WDFMEMORY = null_mut();
        // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
        let mut buffer: PVOID = null_mut();

        // SAFETY: The framework owns this nonpaged allocation for the driver lifetime.
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfMemoryCreate,
                WDF_NO_OBJECT_ATTRIBUTES,
                _POOL_TYPE::NonPagedPoolNx,
                RING_TAG,
                RING_SIZE,
                &mut memory,
                &mut buffer,
            )
        };
        if !nt_success(status) {
            return status;
        }

        // 局部变量 lock：保存对应的系统资源或同步对象句柄。
        let mut lock: WDFSPINLOCK = null_mut();
        // SAFETY: A top-level spin lock may use default object attributes.
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfSpinLockCreate,
                WDF_NO_OBJECT_ATTRIBUTES,
                &mut lock,
            )
        };
        if !nt_success(status) {
            return status;
        }

        // SAFETY: DriverEntry is single-threaded and no callback can access the
        // ring before initialization returns.
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.state.get() };
        state.memory = memory;
        state.buffer = buffer.cast();
        state.lock = lock;
        // SAFETY: The allocation is valid for RING_SIZE bytes.
        unsafe { core::ptr::write_bytes(state.buffer, 0, RING_SIZE) };
        STATUS_SUCCESS
    }

    // 函数 add_port：添加并登记指定对象。
    pub unsafe fn add_port(&self, index: u16) -> NTSTATUS {
        if !(1..=256).contains(&index) {
            return STATUS_INVALID_PARAMETER;
        }
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants exclusive state access.
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.state.get() };
        // 局部变量 status：保存操作返回的状态码或结果。
        let status = if Self::bit(state, index) {
            STATUS_SUCCESS
        } else if state.monitored_count as usize >= MAX_MONITORED_PORTS {
            STATUS_INSUFFICIENT_RESOURCES
        } else {
            Self::set_bit(state, index, true);
            state.monitored_count += 1;
            STATUS_SUCCESS
        };
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };
        status
    }

    // 函数 remove_port：移除指定对象并清理关联状态。
    pub unsafe fn remove_port(&self, index: u16) -> NTSTATUS {
        if !(1..=256).contains(&index) {
            return STATUS_INVALID_PARAMETER;
        }
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants exclusive state access.
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.state.get() };
        if Self::bit(state, index) {
            Self::set_bit(state, index, false);
            state.monitored_count -= 1;
        }
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };
        STATUS_SUCCESS
    }

    // 函数 query_ports：查询并返回对应状态或标识值。
    pub unsafe fn query_ports(&self, output: &mut PortList) {
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants stable state access.
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &*self.state.get() };
        for index in 1u16..=256 {
            if !Self::bit(state, index) {
                continue;
            }
            // 局部变量 cursor：保存当前处理步骤所需的中间值。
            let cursor = output.count as usize;
            if cursor == output.ports.len() {
                break;
            }
            output.ports[cursor] = PortStatus {
                name: format_port_name(index),
                present: u8::from(state.present_counts[index as usize] != 0),
                monitoring: 1,
                reserved: 0,
            };
            output.count += 1;
        }
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };
    }

    // 函数 update_presence：更新对应配置或运行状态。
    pub unsafe fn update_presence(&self, index: u16, present: bool) {
        if !(1..=256).contains(&index) {
            return;
        }
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants exclusive state access.
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.state.get() };
        // 局部变量 count：保存长度、数量或容量限制。
        let count = &mut state.present_counts[index as usize];
        if present {
            *count = count.saturating_add(1);
        } else {
            *count = count.saturating_sub(1);
        }
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };
    }

    // 函数 is_monitored：检查输入或当前状态是否满足约束。
    pub unsafe fn is_monitored(&self, index: u16) -> bool {
        if !(1..=256).contains(&index) {
            return false;
        }
        // SAFETY: Initialization publishes the lock before callbacks can reach this method.
        // 局部变量 lock：保存对应的系统资源或同步对象句柄。
        let lock = unsafe { (*self.state.get()).lock };
        // SAFETY: This WDF lock exclusively protects `state`.
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { SpinLockGuard::acquire(lock, &self.state) };
        Self::bit(&state, index)
    }

    #[allow(clippy::too_many_arguments)]
    // 函数 append：添加并登记指定对象。
    pub unsafe fn append(
        &self,
        direction: Direction,
        port_index: u16,
        process_id: u32,
        status: NTSTATUS,
        payload: *const u8,
        original_size: usize,
    ) -> bool {
        if !(1..=256).contains(&port_index) {
            return false;
        }

        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants exclusive state access.
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.state.get() };
        if state.buffer.is_null() || !Self::bit(state, port_index) {
            // SAFETY: Paired with acquire above.
            unsafe { self.release() };
            return false;
        }

        // 局部变量 sequence：保存当前对象的编号、位置或唯一标识。
        let sequence = state.next_sequence;
        state.next_sequence = state.next_sequence.saturating_add(1);
        if sequence > SLOT_COUNT as u64 {
            state.events_overwritten = state.events_overwritten.saturating_add(1);
        }

        // 局部变量 payload_size：保存长度、数量或容量限制。
        let payload_size = min(original_size, MAX_PAYLOAD);
        // 局部变量 record_size：保存长度、数量或容量限制。
        let record_size = align8(size_of::<EventHeader>() + payload_size);
        // 局部变量 flags：保存当前处理步骤所需的中间值。
        let mut flags = 0;
        if payload_size < original_size {
            flags |= EVENT_FLAG_TRUNCATED;
        }

        // 局部变量 header：保存当前处理步骤所需的中间值。
        let header = EventHeader {
            magic: EVENT_MAGIC,
            record_size: record_size as u32,
            flags,
            process_id,
            sequence,
            timestamp_qpc: query_performance_counter(),
            status,
            payload_size: payload_size as u32,
            original_size: original_size.min(u32::MAX as usize) as u32,
            direction: direction as u8,
            reserved0: [0; 3],
            port_name: format_port_name(port_index),
        };

        // 局部变量 slot：保存当前处理步骤所需的中间值。
        let slot = ((sequence - 1) as usize % SLOT_COUNT) * SLOT_SIZE;
        // SAFETY: slot selects one complete fixed-size allocation slot. The
        // caller guarantees payload is valid for payload_size bytes.
        unsafe {
            // 局部变量 destination：保存当前处理步骤所需的中间值。
            let destination = state.buffer.add(slot);
            copy_nonoverlapping(
                (&raw const header).cast::<u8>(),
                destination,
                size_of::<EventHeader>(),
            );
            if payload_size != 0 && !payload.is_null() {
                copy_nonoverlapping(
                    payload,
                    destination.add(size_of::<EventHeader>()),
                    payload_size,
                );
            }
            // 局部变量 padding：保存当前处理步骤所需的中间值。
            let padding = record_size - size_of::<EventHeader>() - payload_size;
            if padding != 0 {
                core::ptr::write_bytes(
                    destination.add(size_of::<EventHeader>() + payload_size),
                    0,
                    padding,
                );
            }
        }
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };
        true
    }

    // 函数 copy_since：复制或组合数据并生成完整结果。
    pub unsafe fn copy_since(
        &self,
        cursor: &mut u64,
        output: *mut u8,
        output_size: usize,
        bytes_written: &mut usize,
    ) -> NTSTATUS {
        *bytes_written = 0;
        if output.is_null() || output_size < size_of::<EventHeader>() {
            return STATUS_BUFFER_TOO_SMALL;
        }

        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants exclusive cursor and stable ring access.
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &*self.state.get() };
        // 局部变量 next：保存当前处理步骤所需的中间值。
        let next = state.next_sequence;
        // 局部变量 oldest：保存当前处理步骤所需的中间值。
        let oldest = max(1, next.saturating_sub(SLOT_COUNT as u64));
        // 局部变量 reader_overflow：保存当前处理步骤所需的中间值。
        let reader_overflow = *cursor < oldest;
        if reader_overflow {
            *cursor = oldest;
        }
        if *cursor >= next {
            // SAFETY: Paired with acquire above.
            unsafe { self.release() };
            return STATUS_NO_MORE_ENTRIES;
        }

        // 局部变量 written：保存当前处理步骤所需的中间值。
        let mut written = 0usize;
        // 局部变量 first_record：保存当前处理的二进制数据或缓冲区。
        let mut first_record = true;
        while *cursor < next {
            // 局部变量 sequence：保存当前对象的编号、位置或唯一标识。
            let sequence = *cursor;
            // 局部变量 slot：保存当前处理步骤所需的中间值。
            let slot = ((sequence - 1) as usize % SLOT_COUNT) * SLOT_SIZE;
            // SAFETY: The ring lock prevents this slot from changing while read.
            // 局部变量 header：保存当前处理步骤所需的中间值。
            let header = unsafe { &*state.buffer.add(slot).cast::<EventHeader>() };
            if header.magic != EVENT_MAGIC || header.sequence != sequence {
                *cursor += 1;
                continue;
            }
            // 局部变量 record_size：保存长度、数量或容量限制。
            let record_size = header.record_size as usize;
            if record_size < size_of::<EventHeader>() || record_size > SLOT_SIZE {
                *cursor += 1;
                continue;
            }
            if written + record_size > output_size {
                break;
            }

            // SAFETY: Source and destination ranges are valid and nonoverlapping.
            unsafe {
                copy_nonoverlapping(state.buffer.add(slot), output.add(written), record_size);
                if first_record && reader_overflow {
                    (*output.add(written).cast::<EventHeader>()).flags |=
                        EVENT_FLAG_READER_OVERFLOW;
                }
            }
            written += record_size;
            *cursor += 1;
            first_record = false;
        }
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };

        *bytes_written = written;
        if written != 0 {
            STATUS_SUCCESS
        } else {
            STATUS_BUFFER_TOO_SMALL
        }
    }

    // 函数 next_sequence：封装对应处理步骤，并集中管理其状态与错误边界。
    pub unsafe fn next_sequence(&self) -> u64 {
        // SAFETY: Initialization publishes the lock before callbacks can reach this method.
        // 局部变量 lock：保存对应的系统资源或同步对象句柄。
        let lock = unsafe { (*self.state.get()).lock };
        // SAFETY: This WDF lock exclusively protects `state`.
        unsafe { SpinLockGuard::acquire(lock, &self.state) }.next_sequence
    }

    // 函数 bit：封装对应处理步骤，并集中管理其状态与错误边界。
    fn bit(state: &EventRingState, index: u16) -> bool {
        // 局部变量 bit：保存当前处理步骤所需的中间值。
        let bit = (index - 1) as usize;
        (state.monitored_bits[bit / 64] & (1u64 << (bit % 64))) != 0
    }

    // 函数 set_bit：更新对应配置或运行状态。
    fn set_bit(state: &mut EventRingState, index: u16, enabled: bool) {
        // 局部变量 bit：保存当前处理步骤所需的中间值。
        let bit = (index - 1) as usize;
        // 局部变量 mask：保存当前处理步骤所需的中间值。
        let mask = 1u64 << (bit % 64);
        if enabled {
            state.monitored_bits[bit / 64] |= mask;
        } else {
            state.monitored_bits[bit / 64] &= !mask;
        }
    }

    // 函数 acquire：获取资源所有权并防止并发冲突。
    unsafe fn acquire(&self) {
        // SAFETY: Initialization publishes a live WDF spin lock before callbacks.
        // 局部变量 lock：保存对应的系统资源或同步对象句柄。
        let lock = unsafe { (*self.state.get()).lock };
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, lock) };
    }

    // 函数 release：释放持有的句柄、内存或同步资源。
    unsafe fn release(&self) {
        // SAFETY: The current thread owns this WDF spin lock.
        // 局部变量 lock：保存对应的系统资源或同步对象句柄。
        let lock = unsafe { (*self.state.get()).lock };
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, lock) };
    }
}

// 常量或全局状态 fn：保存当前处理步骤所需的中间值。
const fn align8(value: usize) -> usize {
    (value + 7) & !7
}

// 函数 query_performance_counter：查询并返回对应状态或标识值。
fn query_performance_counter() -> i64 {
    // SAFETY: The optional frequency output points to a valid local.
    unsafe {
        // 局部变量 frequency：保存当前处理步骤所需的中间值。
        let mut frequency = 0i64;
        KeQueryPerformanceCounter(&raw mut frequency)
    }
}

// 常量或全局状态 EVENT_RING：保存当前处理步骤所需的中间值。
pub static EVENT_RING: EventRing = EventRing::uninitialized();

unsafe extern "system" {
    // 函数 KeQueryPerformanceCounter：封装对应处理步骤，并集中管理其状态与错误边界。
    fn KeQueryPerformanceCounter(performance_frequency: *mut i64) -> i64;
}
