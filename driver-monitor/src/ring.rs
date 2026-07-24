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

use crate::abi::{
    Direction, EVENT_FLAG_READER_OVERFLOW, EVENT_FLAG_TRUNCATED, EVENT_MAGIC, EventHeader,
    MAX_MONITORED_PORTS, MAX_PAYLOAD, PortList, PortStatus, format_port_name,
};

const RING_TAG: ULONG = u32::from_be_bytes(*b"nMCm");
const SLOT_COUNT: usize = 1024;
const SLOT_SIZE: usize = align8(size_of::<EventHeader>() + MAX_PAYLOAD);
const RING_SIZE: usize = SLOT_COUNT * SLOT_SIZE;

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

pub struct EventRing {
    state: UnsafeCell<EventRingState>,
}

// Every concurrent access to mutable state is serialized by `state.lock`.
unsafe impl Sync for EventRing {}

impl EventRing {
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

    pub unsafe fn initialize(&self) -> NTSTATUS {
        let mut memory: WDFMEMORY = null_mut();
        let mut buffer: PVOID = null_mut();

        // SAFETY: The framework owns this nonpaged allocation for the driver lifetime.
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
        // SAFETY: A top-level spin lock may use default object attributes.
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
        let state = unsafe { &mut *self.state.get() };
        state.memory = memory;
        state.buffer = buffer.cast();
        state.lock = lock;
        // SAFETY: The allocation is valid for RING_SIZE bytes.
        unsafe { core::ptr::write_bytes(state.buffer, 0, RING_SIZE) };
        STATUS_SUCCESS
    }

    pub unsafe fn reset_for_teardown(&self) {
        // SAFETY: WDF invokes driver cleanup after child callbacks have drained.
        let state = unsafe { &mut *self.state.get() };
        state.buffer = null_mut();
        state.memory = null_mut();
        state.lock = null_mut();
    }

    pub unsafe fn add_port(&self, index: u16) -> NTSTATUS {
        if !(1..=256).contains(&index) {
            return STATUS_INVALID_PARAMETER;
        }
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants exclusive state access.
        let state = unsafe { &mut *self.state.get() };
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

    pub unsafe fn remove_port(&self, index: u16) -> NTSTATUS {
        if !(1..=256).contains(&index) {
            return STATUS_INVALID_PARAMETER;
        }
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants exclusive state access.
        let state = unsafe { &mut *self.state.get() };
        if Self::bit(state, index) {
            Self::set_bit(state, index, false);
            state.monitored_count -= 1;
        }
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };
        STATUS_SUCCESS
    }

    pub unsafe fn query_ports(&self, output: &mut PortList) {
        *output = PortList::empty();
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants stable state access.
        let state = unsafe { &*self.state.get() };
        for index in 1u16..=256 {
            if !Self::bit(state, index) {
                continue;
            }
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

    pub unsafe fn update_presence(&self, index: u16, present: bool) {
        if !(1..=256).contains(&index) {
            return;
        }
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants exclusive state access.
        let state = unsafe { &mut *self.state.get() };
        let count = &mut state.present_counts[index as usize];
        if present {
            *count = count.saturating_add(1);
        } else {
            *count = count.saturating_sub(1);
        }
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };
    }

    pub unsafe fn is_monitored(&self, index: u16) -> bool {
        if !(1..=256).contains(&index) {
            return false;
        }
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants stable state access.
        let monitored = unsafe { Self::bit(&*self.state.get(), index) };
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };
        monitored
    }

    #[allow(clippy::too_many_arguments)]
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
        let state = unsafe { &mut *self.state.get() };
        if state.buffer.is_null() || !Self::bit(state, port_index) {
            // SAFETY: Paired with acquire above.
            unsafe { self.release() };
            return false;
        }

        let sequence = state.next_sequence;
        state.next_sequence = state.next_sequence.saturating_add(1);
        if sequence > SLOT_COUNT as u64 {
            state.events_overwritten = state.events_overwritten.saturating_add(1);
        }

        let payload_size = min(original_size, MAX_PAYLOAD);
        let record_size = align8(size_of::<EventHeader>() + payload_size);
        let mut flags = 0;
        if payload_size < original_size {
            flags |= EVENT_FLAG_TRUNCATED;
        }

        let header = EventHeader {
            magic: EVENT_MAGIC,
            abi_version: crate::abi::ABI_VERSION,
            header_size: EventHeader::size(),
            record_size: record_size as u32,
            flags,
            sequence,
            timestamp_qpc: query_performance_counter(),
            process_id,
            direction: direction as u8,
            reserved0: [0; 3],
            status,
            payload_size: payload_size as u32,
            original_size: original_size.min(u32::MAX as usize) as u32,
            port_name: format_port_name(port_index),
            reserved1: 0,
        };

        let slot = ((sequence - 1) as usize % SLOT_COUNT) * SLOT_SIZE;
        // SAFETY: slot selects one complete fixed-size allocation slot. The
        // caller guarantees payload is valid for payload_size bytes.
        unsafe {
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
        let state = unsafe { &*self.state.get() };
        let next = state.next_sequence;
        let oldest = max(1, next.saturating_sub(SLOT_COUNT as u64));
        let reader_overflow = *cursor < oldest;
        if reader_overflow {
            *cursor = oldest;
        }
        if *cursor >= next {
            // SAFETY: Paired with acquire above.
            unsafe { self.release() };
            return STATUS_NO_MORE_ENTRIES;
        }

        let mut written = 0usize;
        let mut first_record = true;
        while *cursor < next {
            let sequence = *cursor;
            let slot = ((sequence - 1) as usize % SLOT_COUNT) * SLOT_SIZE;
            // SAFETY: The ring lock prevents this slot from changing while read.
            let header = unsafe { &*state.buffer.add(slot).cast::<EventHeader>() };
            if header.magic != EVENT_MAGIC || header.sequence != sequence {
                *cursor += 1;
                continue;
            }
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

    pub unsafe fn next_sequence(&self) -> u64 {
        // SAFETY: Initialization creates the lock before public use.
        unsafe { self.acquire() };
        // SAFETY: The held spin lock grants stable state access.
        let sequence = unsafe { (*self.state.get()).next_sequence };
        // SAFETY: Paired with acquire above.
        unsafe { self.release() };
        sequence
    }

    fn bit(state: &EventRingState, index: u16) -> bool {
        let bit = (index - 1) as usize;
        (state.monitored_bits[bit / 64] & (1u64 << (bit % 64))) != 0
    }

    fn set_bit(state: &mut EventRingState, index: u16, enabled: bool) {
        let bit = (index - 1) as usize;
        let mask = 1u64 << (bit % 64);
        if enabled {
            state.monitored_bits[bit / 64] |= mask;
        } else {
            state.monitored_bits[bit / 64] &= !mask;
        }
    }

    unsafe fn acquire(&self) {
        // SAFETY: Initialization publishes a live WDF spin lock before callbacks.
        let lock = unsafe { (*self.state.get()).lock };
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, lock) };
    }

    unsafe fn release(&self) {
        // SAFETY: The current thread owns this WDF spin lock.
        let lock = unsafe { (*self.state.get()).lock };
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, lock) };
    }
}

const fn align8(value: usize) -> usize {
    (value + 7) & !7
}

fn query_performance_counter() -> i64 {
    // SAFETY: The optional frequency output points to a valid local.
    unsafe {
        let mut frequency = 0i64;
        KeQueryPerformanceCounter(&raw mut frequency)
    }
}

pub static EVENT_RING: EventRing = EventRing::uninitialized();

unsafe extern "system" {
    fn KeQueryPerformanceCounter(performance_frequency: *mut i64) -> i64;
}
