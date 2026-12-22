//! Both control devices belong to the combined driver, not to one port.
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use wdk_sys::{WDFDEVICE, WDFOBJECT, call_unsafe_wdf_function_binding};

const CLOSING: usize = usize::MAX;
static USERS: AtomicUsize = AtomicUsize::new(0);
static MONITOR: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());
static VIRTUAL: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

/// # Safety
/// Register each new control device once before DriverEntry completes.
pub unsafe fn register(device: WDFDEVICE, virtual_port: bool) {
    let slot = if virtual_port { &VIRTUAL } else { &MONITOR };
    slot.store(device.cast(), Ordering::Release);
}

/// Reserve before WdfDeviceCreate to serialize with the last PnP cleanup.
pub fn acquire() -> bool {
    USERS
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
        .is_ok()
}

/// # Safety
/// Release once at PASSIVE_LEVEL on create failure or device cleanup.
pub unsafe fn release() {
    if USERS.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| match n {
        0 | CLOSING => None,
        1 => Some(CLOSING),
        _ => Some(n - 1),
    }) == Ok(1)
    {
        unsafe { delete_controls() };
    }
}

/// # Safety
/// Only on DriverEntry failure or after all PnP device users have drained.
pub unsafe fn delete_controls() {
    for slot in [&VIRTUAL, &MONITOR] {
        let handle = slot.swap(null_mut(), Ordering::AcqRel);
        if !handle.is_null() {
            unsafe { call_unsafe_wdf_function_binding!(WdfObjectDelete, handle as WDFOBJECT) };
        }
    }
}
