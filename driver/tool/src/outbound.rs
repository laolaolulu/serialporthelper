//! 模块职责：实现从虚拟串口驱动流向用户态数据通道的出站帧环形缓冲区。

use core::cell::UnsafeCell;
use core::cmp::min;
use core::mem::size_of;
use core::ptr::{copy, copy_nonoverlapping, null_mut};

use com_abi::align8;
use com_abi::virtual_port::{
    Direction, FRAME_FLAG_BEGIN, FRAME_FLAG_CONTINUE, FRAME_FLAG_END, FRAME_MAGIC, FrameHeader,
    MAX_FRAME_PAYLOAD, OUTBOUND_SLOT_COUNT,
};
use wdk::nt_success;
use wdk_sys::{
    _POOL_TYPE, NTSTATUS, PVOID, STATUS_BUFFER_TOO_SMALL, STATUS_DEVICE_BUSY,
    STATUS_INSUFFICIENT_RESOURCES, STATUS_NO_MORE_ENTRIES, STATUS_SUCCESS, ULONG,
    WDF_NO_OBJECT_ATTRIBUTES, WDFMEMORY, WDFSPINLOCK, call_unsafe_wdf_function_binding,
};

/// 单个环形槽位的固定容量，包含帧头、最大载荷和 8 字节对齐填充。
// 常量或全局状态 SLOT_SIZE：保存长度、数量或容量限制。
const SLOT_SIZE: usize = align8(size_of::<FrameHeader>() + MAX_FRAME_PAYLOAD);
/// 预分配非分页环形缓冲区的总字节数。
// 常量或全局状态 RING_SIZE：保存长度、数量或容量限制。
const RING_SIZE: usize = OUTBOUND_SLOT_COUNT * SLOT_SIZE;
/// 标识环形缓冲区非分页内存的四字符池标签。
// 常量或全局状态 RING_TAG：保存当前处理步骤所需的中间值。
const RING_TAG: ULONG = u32::from_be_bytes(*b"trvC");

/// 由自旋锁保护的发送环形队列状态。
// 结构体 RingState：集中表达该模块中的相关数据和行为。
struct RingState {
    /// 拥有缓冲区生命周期的 WDF 内存对象。
    memory: WDFMEMORY,
    /// 指向 `memory` 数据区的首地址。
    buffer: *mut u8,
    /// 保护游标、计数器和槽位内容。
    lock: WDFSPINLOCK,
    /// 下一条待读帧的槽位索引。
    head: usize,
    /// 当前已占用槽位数。
    count: usize,
    /// 下一帧使用的全局序号。
    next_sequence: u64,
    /// 下一次串口写操作使用的重组标识。
    next_write_id: u64,
}

/// 可由多个 KMDF 回调共享的固定容量发送环。
// 结构体 OutboundRing：集中表达该模块中的相关数据和行为。
pub struct OutboundRing(UnsafeCell<RingState>);
// SAFETY：所有共享字段和缓冲区内容都在内部自旋锁下访问。
unsafe impl Sync for OutboundRing {}

impl OutboundRing {
    /// 构造尚未分配内存和自旋锁的静态初始状态。
    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
    pub const fn uninitialized() -> Self {
        Self(UnsafeCell::new(RingState {
            memory: null_mut(),
            buffer: null_mut(),
            lock: null_mut(),
            head: 0,
            count: 0,
            next_sequence: 1,
            next_write_id: 1,
        }))
    }

    /// 分配非分页槽位内存并创建保护队列的自旋锁。
    // 函数 initialize：初始化所需资源和运行状态。
    pub unsafe fn initialize(&self) -> NTSTATUS {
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
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.0.get() };
        state.memory = memory;
        state.buffer = buffer.cast();
        state.lock = lock;
        unsafe { core::ptr::write_bytes(state.buffer, 0, RING_SIZE) };
        STATUS_SUCCESS
    }

    /// 将一次串口写操作切分成一个或多个 ABI 帧并原子入队。
    // 函数 push：添加并登记指定对象。
    pub unsafe fn push(&self, port: u16, payload: *const u8, length: usize) -> NTSTATUS {
        // 局部变量 chunks：保存当前处理步骤所需的中间值。
        let chunks = if length == 0 {
            1
        } else {
            length.div_ceil(MAX_FRAME_PAYLOAD)
        };
        if chunks > OUTBOUND_SLOT_COUNT {
            return STATUS_INSUFFICIENT_RESOURCES;
        }
        unsafe { self.acquire() };
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.0.get() };
        if OUTBOUND_SLOT_COUNT - state.count < chunks {
            unsafe { self.release() };
            return STATUS_DEVICE_BUSY;
        }
        // 局部变量 write_id：保存当前对象的编号、位置或唯一标识。
        let write_id = state.next_write_id;
        state.next_write_id = state.next_write_id.saturating_add(1);
        // 局部变量 offset：保存当前对象的编号、位置或唯一标识。
        let mut offset = 0usize;
        for chunk in 0..chunks {
            // 局部变量 payload_size：保存长度、数量或容量限制。
            let payload_size = min(length.saturating_sub(offset), MAX_FRAME_PAYLOAD);
            // 局部变量 slot_index：保存当前对象的编号、位置或唯一标识。
            let slot_index = (state.head + state.count) % OUTBOUND_SLOT_COUNT;
            // 局部变量 slot：保存当前处理步骤所需的中间值。
            let slot = unsafe { state.buffer.add(slot_index * SLOT_SIZE) };
            // 局部变量 sequence：保存当前对象的编号、位置或唯一标识。
            let sequence = state.next_sequence;
            state.next_sequence = state.next_sequence.saturating_add(1);
            // 局部变量 flags：保存当前处理步骤所需的中间值。
            let mut flags = 0;
            if chunk == 0 {
                flags |= FRAME_FLAG_BEGIN;
            } else {
                flags |= FRAME_FLAG_CONTINUE;
            }
            if chunk + 1 == chunks {
                flags |= FRAME_FLAG_END;
            }
            // 局部变量 record_size：保存长度、数量或容量限制。
            let record_size = align8(size_of::<FrameHeader>() + payload_size);
            // 局部变量 header：保存当前处理步骤所需的中间值。
            let header = FrameHeader {
                magic: FRAME_MAGIC,
                record_size: record_size as u32,
                flags,
                payload_size: payload_size as u32,
                sequence,
                write_id,
                port,
                direction: Direction::ComToController as u8,
                reserved: [0; 5],
            };
            unsafe {
                copy_nonoverlapping(
                    (&raw const header).cast::<u8>(),
                    slot,
                    size_of::<FrameHeader>(),
                );
                if payload_size != 0 {
                    copy_nonoverlapping(
                        payload.add(offset),
                        slot.add(size_of::<FrameHeader>()),
                        payload_size,
                    );
                }
                // 局部变量 padding：保存当前处理步骤所需的中间值。
                let padding = record_size - size_of::<FrameHeader>() - payload_size;
                if padding != 0 {
                    core::ptr::write_bytes(
                        slot.add(size_of::<FrameHeader>() + payload_size),
                        0,
                        padding,
                    );
                }
            }
            state.count += 1;
            offset += payload_size;
        }
        unsafe { self.release() };
        STATUS_SUCCESS
    }

    /// 把尽可能多的完整帧复制到调用方缓冲区并推进读游标。
    // 函数 pop_into：封装对应处理步骤，并集中管理其状态与错误边界。
    pub unsafe fn pop_into(
        &self,
        output: *mut u8,
        output_size: usize,
        written: &mut usize,
    ) -> NTSTATUS {
        *written = 0;
        if output.is_null() || output_size < size_of::<FrameHeader>() {
            return STATUS_BUFFER_TOO_SMALL;
        }
        unsafe { self.acquire() };
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.0.get() };
        if state.count == 0 {
            unsafe { self.release() };
            return STATUS_NO_MORE_ENTRIES;
        }
        while state.count != 0 {
            // 局部变量 slot：保存当前处理步骤所需的中间值。
            let slot = unsafe { state.buffer.add(state.head * SLOT_SIZE) };
            // 局部变量 header：保存当前处理步骤所需的中间值。
            let header = unsafe { &*slot.cast::<FrameHeader>() };
            // 局部变量 record_size：保存长度、数量或容量限制。
            let record_size = header.record_size as usize;
            if *written + record_size > output_size {
                break;
            }
            unsafe { copy_nonoverlapping(slot, output.add(*written), record_size) };
            *written += record_size;
            state.head = (state.head + 1) % OUTBOUND_SLOT_COUNT;
            state.count -= 1;
        }
        unsafe { self.release() };
        if *written == 0 {
            STATUS_BUFFER_TOO_SMALL
        } else {
            STATUS_SUCCESS
        }
    }

    /// 统计指定端口尚未被控制端读取的载荷字节数。
    // 函数 queued_for_port：封装对应处理步骤，并集中管理其状态与错误边界。
    pub unsafe fn queued_for_port(&self, port: u16) -> u32 {
        unsafe { self.acquire() };
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &*self.0.get() };
        // 局部变量 total：保存当前处理步骤所需的中间值。
        let mut total = 0u32;
        for index in 0..state.count {
            // 局部变量 slot_index：保存当前对象的编号、位置或唯一标识。
            let slot_index = (state.head + index) % OUTBOUND_SLOT_COUNT;
            // 局部变量 header：保存当前处理步骤所需的中间值。
            let header = unsafe {
                &*state
                    .buffer
                    .add(slot_index * SLOT_SIZE)
                    .cast::<FrameHeader>()
            };
            if header.port == port {
                total = total.saturating_add(header.payload_size);
            }
        }
        unsafe { self.release() };
        total
    }

    /// 原地压缩队列，删除属于指定端口的全部帧。
    // 函数 clear_port：移除指定对象并清理关联状态。
    pub unsafe fn clear_port(&self, port: u16) {
        unsafe { self.acquire() };
        // 局部变量 state：保存当前请求、上下文或配置状态。
        let state = unsafe { &mut *self.0.get() };
        // 局部变量 original_count：保存长度、数量或容量限制。
        let original_count = state.count;
        // 局部变量 kept：保存当前处理步骤所需的中间值。
        let mut kept = 0usize;
        for index in 0..original_count {
            // 局部变量 source_index：保存当前对象的编号、位置或唯一标识。
            let source_index = (state.head + index) % OUTBOUND_SLOT_COUNT;
            // 局部变量 source：保存当前处理步骤所需的中间值。
            let source = unsafe { state.buffer.add(source_index * SLOT_SIZE) };
            // 局部变量 header：保存当前处理步骤所需的中间值。
            let header = unsafe { &*source.cast::<FrameHeader>() };
            if header.port == port {
                continue;
            }
            // 局部变量 destination_index：保存当前对象的编号、位置或唯一标识。
            let destination_index = (state.head + kept) % OUTBOUND_SLOT_COUNT;
            if destination_index != source_index {
                // 局部变量 destination：保存当前处理步骤所需的中间值。
                let destination = unsafe { state.buffer.add(destination_index * SLOT_SIZE) };
                unsafe { copy(source, destination, SLOT_SIZE) };
            }
            kept += 1;
        }
        state.count = kept;
        unsafe { self.release() };
    }

    /// 获取发送环自旋锁。
    // 函数 acquire：获取资源所有权并防止并发冲突。
    unsafe fn acquire(&self) {
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*self.0.get()).lock) };
    }
    /// 释放发送环自旋锁。
    // 函数 release：释放持有的句柄、内存或同步资源。
    unsafe fn release(&self) {
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*self.0.get()).lock) };
    }
}

/// 驱动生命周期内唯一的虚拟串口发送环。
// 常量或全局状态 OUTBOUND：保存当前处理步骤所需的中间值。
pub static OUTBOUND: OutboundRing = OutboundRing::uninitialized();
