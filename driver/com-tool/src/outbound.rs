use core::cell::UnsafeCell;
use core::cmp::min;
use core::mem::size_of;
use core::ptr::{copy, copy_nonoverlapping, null_mut};

use com_abi::virtual_port::{
    ABI_VERSION, Direction, FRAME_FLAG_BEGIN, FRAME_FLAG_CONTINUE, FRAME_FLAG_END, FRAME_MAGIC,
    FrameHeader, MAX_FRAME_PAYLOAD, OUTBOUND_SLOT_COUNT, align8,
};
use wdk::nt_success;
use wdk_sys::{
    _POOL_TYPE, NTSTATUS, PVOID, STATUS_BUFFER_TOO_SMALL, STATUS_DEVICE_BUSY,
    STATUS_INSUFFICIENT_RESOURCES, STATUS_NO_MORE_ENTRIES, STATUS_SUCCESS, ULONG,
    WDF_NO_OBJECT_ATTRIBUTES, WDFMEMORY, WDFSPINLOCK, call_unsafe_wdf_function_binding,
};

const SLOT_SIZE: usize = align8(size_of::<FrameHeader>() + MAX_FRAME_PAYLOAD);
const RING_SIZE: usize = OUTBOUND_SLOT_COUNT * SLOT_SIZE;
const RING_TAG: ULONG = u32::from_be_bytes(*b"trvC");

struct RingState {
    memory: WDFMEMORY,
    buffer: *mut u8,
    lock: WDFSPINLOCK,
    head: usize,
    count: usize,
    next_sequence: u64,
    next_write_id: u64,
}

pub struct OutboundRing(UnsafeCell<RingState>);
unsafe impl Sync for OutboundRing {}

impl OutboundRing {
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

    pub unsafe fn initialize(&self) -> NTSTATUS {
        let mut memory: WDFMEMORY = null_mut();
        let mut buffer: PVOID = null_mut();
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
        let mut lock: WDFSPINLOCK = null_mut();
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
        let state = unsafe { &mut *self.0.get() };
        state.memory = memory;
        state.buffer = buffer.cast();
        state.lock = lock;
        unsafe { core::ptr::write_bytes(state.buffer, 0, RING_SIZE) };
        STATUS_SUCCESS
    }

    pub unsafe fn push(&self, port: u16, payload: *const u8, length: usize) -> NTSTATUS {
        let chunks = if length == 0 {
            1
        } else {
            length.div_ceil(MAX_FRAME_PAYLOAD)
        };
        if chunks > OUTBOUND_SLOT_COUNT {
            return STATUS_INSUFFICIENT_RESOURCES;
        }
        unsafe { self.acquire() };
        let state = unsafe { &mut *self.0.get() };
        if OUTBOUND_SLOT_COUNT - state.count < chunks {
            unsafe { self.release() };
            return STATUS_DEVICE_BUSY;
        }
        let write_id = state.next_write_id;
        state.next_write_id = state.next_write_id.saturating_add(1);
        let mut offset = 0usize;
        for chunk in 0..chunks {
            let payload_size = min(length.saturating_sub(offset), MAX_FRAME_PAYLOAD);
            let slot_index = (state.head + state.count) % OUTBOUND_SLOT_COUNT;
            let slot = unsafe { state.buffer.add(slot_index * SLOT_SIZE) };
            let sequence = state.next_sequence;
            state.next_sequence = state.next_sequence.saturating_add(1);
            let mut flags = 0;
            if chunk == 0 {
                flags |= FRAME_FLAG_BEGIN;
            } else {
                flags |= FRAME_FLAG_CONTINUE;
            }
            if chunk + 1 == chunks {
                flags |= FRAME_FLAG_END;
            }
            let record_size = align8(size_of::<FrameHeader>() + payload_size);
            let header = FrameHeader {
                magic: FRAME_MAGIC,
                abi_version: ABI_VERSION,
                header_size: FrameHeader::size(),
                record_size: record_size as u32,
                flags,
                sequence,
                write_id,
                port,
                direction: Direction::ComToController as u8,
                reserved0: 0,
                payload_size: payload_size as u32,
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
        let state = unsafe { &mut *self.0.get() };
        if state.count == 0 {
            unsafe { self.release() };
            return STATUS_NO_MORE_ENTRIES;
        }
        while state.count != 0 {
            let slot = unsafe { state.buffer.add(state.head * SLOT_SIZE) };
            let header = unsafe { &*slot.cast::<FrameHeader>() };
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

    pub unsafe fn queued_for_port(&self, port: u16) -> u32 {
        unsafe { self.acquire() };
        let state = unsafe { &*self.0.get() };
        let mut total = 0u32;
        for index in 0..state.count {
            let slot_index = (state.head + index) % OUTBOUND_SLOT_COUNT;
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

    pub unsafe fn clear_port(&self, port: u16) {
        unsafe { self.acquire() };
        let state = unsafe { &mut *self.0.get() };
        let original_count = state.count;
        let mut kept = 0usize;
        for index in 0..original_count {
            let source_index = (state.head + index) % OUTBOUND_SLOT_COUNT;
            let source = unsafe { state.buffer.add(source_index * SLOT_SIZE) };
            let header = unsafe { &*source.cast::<FrameHeader>() };
            if header.port == port {
                continue;
            }
            let destination_index = (state.head + kept) % OUTBOUND_SLOT_COUNT;
            if destination_index != source_index {
                let destination = unsafe { state.buffer.add(destination_index * SLOT_SIZE) };
                unsafe { copy(source, destination, SLOT_SIZE) };
            }
            kept += 1;
        }
        state.count = kept;
        unsafe { self.release() };
    }

    unsafe fn acquire(&self) {
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, (*self.0.get()).lock) };
    }
    unsafe fn release(&self) {
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, (*self.0.get()).lock) };
    }
}

pub static OUTBOUND: OutboundRing = OutboundRing::uninitialized();
