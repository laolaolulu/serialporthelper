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
struct PortRecord {
    instance_id: u64,
    state: u8,
    is_open: u8,
    child: WDFDEVICE,
}

impl PortRecord {
    const EMPTY: Self = Self {
        instance_id: 0,
        state: PortState::Empty as u8,
        is_open: 0,
        child: null_mut(),
    };
}

struct RegistryState {
    lock: WDFSPINLOCK,
    child_list: WDFCHILDLIST,
    next_instance_id: u64,
    ports: [PortRecord; MAX_PORTS + 1],
}

pub struct PortRegistry(UnsafeCell<RegistryState>);
unsafe impl Sync for PortRegistry {}

impl PortRegistry {
    pub const fn uninitialized() -> Self {
        Self(UnsafeCell::new(RegistryState {
            lock: null_mut(),
            child_list: null_mut(),
            next_instance_id: 1,
            ports: [PortRecord::EMPTY; MAX_PORTS + 1],
        }))
    }

    pub unsafe fn initialize(&self) -> NTSTATUS {
        let mut lock: WDFSPINLOCK = null_mut();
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

    pub unsafe fn set_child_list(&self, list: WDFCHILDLIST) {
        unsafe { self.acquire() };
        unsafe { (*self.0.get()).child_list = list };
        unsafe { self.release() };
    }

    pub unsafe fn child_list(&self) -> WDFCHILDLIST {
        unsafe { self.acquire() };
        let list = unsafe { (*self.0.get()).child_list };
        unsafe { self.release() };
        list
    }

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

    unsafe fn try_reserve(&self, port: u16) -> Result<Option<(u16, u64)>, NTSTATUS> {
        unsafe { self.acquire() };
        let state = unsafe { &mut *self.0.get() };
        if state.child_list.is_null() {
            unsafe { self.release() };
            return Err(STATUS_DEVICE_NOT_READY);
        }
        if state.ports[port as usize].state != PortState::Empty as u8 {
            unsafe { self.release() };
            return Ok(None);
        }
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

    pub unsafe fn attach_child(&self, port: u16, instance_id: u64, child: WDFDEVICE) {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return;
        }
        unsafe { self.acquire() };
        let record = unsafe { &mut (*self.0.get()).ports[port as usize] };
        if record.instance_id == instance_id {
            record.child = child;
        }
        unsafe { self.release() };
    }

    pub unsafe fn mark_ready(&self, port: u16, instance_id: u64) {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return;
        }
        unsafe { self.acquire() };
        let record = unsafe { &mut (*self.0.get()).ports[port as usize] };
        if record.instance_id == instance_id && !record.child.is_null() {
            record.state = PortState::Ready as u8;
        }
        unsafe { self.release() };
    }

    pub unsafe fn begin_remove(&self, port: u16) -> Result<u64, NTSTATUS> {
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
        unsafe { self.release() };
        Ok(instance_id)
    }

    pub unsafe fn clear(&self, port: u16, instance_id: u64) {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return;
        }
        unsafe { self.acquire() };
        let record = unsafe { &mut (*self.0.get()).ports[port as usize] };
        if record.instance_id == instance_id {
            *record = PortRecord::EMPTY;
        }
        unsafe { self.release() };
    }

    pub unsafe fn child(&self, port: u16) -> Option<WDFDEVICE> {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return None;
        }
        unsafe { self.acquire() };
        let record = unsafe { (*self.0.get()).ports[port as usize] };
        unsafe { self.release() };
        (record.state == PortState::Ready as u8 && !record.child.is_null()).then_some(record.child)
    }

    pub unsafe fn set_open(&self, port: u16, open: bool) {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return;
        }
        unsafe { self.acquire() };
        unsafe { (*self.0.get()).ports[port as usize].is_open = u8::from(open) };
        unsafe { self.release() };
    }

    pub unsafe fn state_for_instance(&self, port: u16, instance_id: u64) -> u8 {
        if !(1..=MAX_PORTS as u16).contains(&port) {
            return PortState::Empty as u8;
        }
        unsafe { self.acquire() };
        let record = unsafe { (*self.0.get()).ports[port as usize] };
        unsafe { self.release() };
        if record.instance_id == instance_id {
            record.state
        } else {
            PortState::Empty as u8
        }
    }

    pub unsafe fn query(&self, output: &mut PortList) {
        unsafe { self.acquire() };
        let state = unsafe { &*self.0.get() };
        for port in 1..=MAX_PORTS {
            let record = state.ports[port];
            if record.state == PortState::Empty as u8 {
                continue;
            }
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

    unsafe fn acquire(&self) {
        let lock = unsafe { (*self.0.get()).lock };
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, lock) };
    }

    unsafe fn release(&self) {
        let lock = unsafe { (*self.0.get()).lock };
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, lock) };
    }
}

pub static PORTS: PortRegistry = PortRegistry::uninitialized();

unsafe fn port_link_in_use(port: u16) -> bool {
    let mut buffer = [0u16; 32];
    let prefix = r"\DosDevices\";
    for (index, ch) in prefix.encode_utf16().enumerate() {
        buffer[index] = ch;
    }
    let mut cursor = prefix.encode_utf16().count();
    for &ch in &com_abi::virtual_port::format_port_number(port) {
        if ch == 0 {
            break;
        }
        buffer[cursor] = ch;
        cursor += 1;
    }
    let mut name = UNICODE_STRING {
        Length: (cursor * 2) as u16,
        MaximumLength: (buffer.len() * 2) as u16,
        Buffer: buffer.as_mut_ptr(),
    };
    let mut file: PFILE_OBJECT = null_mut();
    let mut device: PDEVICE_OBJECT = null_mut();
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
