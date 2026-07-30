#![no_std]

use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void};
use core::marker::PhantomData;
use core::mem::size_of;
use core::ptr::null_mut;

use wdk::nt_success;
use wdk_sys::{
    NTSTATUS, PCWDF_OBJECT_CONTEXT_TYPE_INFO, PFN_GET_UNIQUE_CONTEXT_TYPE,
    PFN_WDF_OBJECT_CONTEXT_CLEANUP, PFN_WDF_OBJECT_CONTEXT_DESTROY, PVOID, STATUS_SUCCESS, ULONG,
    WDFOBJECT, WDFREQUEST, WDFSPINLOCK, call_unsafe_wdf_function_binding,
};

#[doc(hidden)]
pub mod __private {
    pub use paste::paste;
}

const EXECUTION_LEVEL_INHERIT: i32 = 1;
const SYNCHRONIZATION_SCOPE_INHERIT: i32 = 1;

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ContextTypeInfo {
    pub size: ULONG,
    pub context_name: *const c_char,
    pub context_size: usize,
    pub unique_type: PCWDF_OBJECT_CONTEXT_TYPE_INFO,
    pub evt_driver_get_unique_context_type: PFN_GET_UNIQUE_CONTEXT_TYPE,
}

// SAFETY: Every field is immutable after static initialization. The raw pointers
// identify static type metadata and are never dereferenced through this value.
unsafe impl Sync for ContextTypeInfo {}

impl ContextTypeInfo {
    pub const fn new(
        context_name: *const c_char,
        context_size: usize,
        unique_type: PCWDF_OBJECT_CONTEXT_TYPE_INFO,
    ) -> Self {
        Self {
            size: size_of::<Self>() as ULONG,
            context_name,
            context_size,
            unique_type,
            evt_driver_get_unique_context_type: None,
        }
    }
}

#[repr(transparent)]
pub struct TypeInfo(ContextTypeInfo);

impl TypeInfo {
    pub const fn new(inner: ContextTypeInfo) -> Self {
        Self(inner)
    }

    pub const fn unique_type(&self) -> PCWDF_OBJECT_CONTEXT_TYPE_INFO {
        self.0.unique_type
    }
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ObjectAttributes {
    pub size: ULONG,
    pub evt_cleanup_callback: PFN_WDF_OBJECT_CONTEXT_CLEANUP,
    pub evt_destroy_callback: PFN_WDF_OBJECT_CONTEXT_DESTROY,
    pub execution_level: i32,
    pub synchronization_scope: i32,
    pub parent_object: WDFOBJECT,
    pub context_size_override: usize,
    pub context_type_info: PCWDF_OBJECT_CONTEXT_TYPE_INFO,
}

impl ObjectAttributes {
    pub const fn new(context_type_info: PCWDF_OBJECT_CONTEXT_TYPE_INFO) -> Self {
        Self {
            size: size_of::<Self>() as ULONG,
            evt_cleanup_callback: None,
            evt_destroy_callback: None,
            execution_level: EXECUTION_LEVEL_INHERIT,
            synchronization_scope: SYNCHRONIZATION_SCOPE_INHERIT,
            parent_object: null_mut(),
            context_size_override: 0,
            context_type_info,
        }
    }

    pub fn as_wdf(&mut self) -> wdk_sys::PWDF_OBJECT_ATTRIBUTES {
        (self as *mut Self).cast::<c_void>().cast()
    }
}

#[macro_export]
#[allow(clippy::crate_in_macro_def)]
macro_rules! context_type_info {
    ($context_type:ident) => {
        $crate::__private::paste! {
            crate::[<WDF_ $context_type:snake:upper _TYPE_INFO>].unique_type()
        }
    };
}

#[macro_export]
macro_rules! declare_context_type_with_name {
    ($context_type:ident, $getter:ident) => {
        $crate::__private::paste! {
            #[unsafe(link_section = ".data")]
            pub static [<WDF_ $context_type:snake:upper _TYPE_INFO>]: $crate::TypeInfo =
                $crate::TypeInfo::new($crate::ContextTypeInfo::new(
                    concat!(stringify!($context_type), '\0').as_bytes().as_ptr().cast(),
                    core::mem::size_of::<$context_type>(),
                    core::ptr::addr_of!([<WDF_ $context_type:snake:upper _TYPE_INFO>]).cast(),
                ));

            /// Returns the typed context associated with a WDF object.
            ///
            /// # Safety
            /// `handle` must be a live object created with this exact context type.
            pub unsafe fn $getter(handle: wdk_sys::WDFOBJECT) -> *mut $context_type {
                // SAFETY: The caller guarantees the handle and context type contract.
                unsafe {
                    wdk_sys::call_unsafe_wdf_function_binding!(
                        WdfObjectGetTypedContextWorker,
                        handle,
                        $crate::context_type_info!($context_type),
                    )
                    .cast()
                }
            }
        }
    };
}

#[macro_export]
macro_rules! declare_context_type {
    ($context_type:ident) => {
        $crate::__private::paste! {
            $crate::declare_context_type_with_name!(
                $context_type,
                [<get_ $context_type:snake>]
            );
        }
    };
}

#[derive(Clone, Copy)]
pub struct Request(WDFREQUEST);

impl Request {
    /// # Safety
    /// `request` must remain live for every operation performed through this value.
    pub const unsafe fn from_raw(request: WDFREQUEST) -> Self {
        Self(request)
    }

    pub fn input<T: Copy>(self) -> Result<T, NTSTATUS> {
        let mut input: PVOID = null_mut();
        // SAFETY: WDF validates that the request owns a readable buffer of this size.
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfRequestRetrieveInputBuffer,
                self.0,
                size_of::<T>(),
                &mut input,
                null_mut(),
            )
        };
        if !nt_success(status) {
            return Err(status);
        }
        // SAFETY: Successful retrieval guarantees at least size_of::<T>() bytes.
        Ok(unsafe { input.cast::<T>().read_unaligned() })
    }

    pub fn write<T: Copy>(self, value: T) -> Result<usize, NTSTATUS> {
        let mut output: PVOID = null_mut();
        // SAFETY: WDF validates that the request owns a writable buffer of this size.
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfRequestRetrieveOutputBuffer,
                self.0,
                size_of::<T>(),
                &mut output,
                null_mut(),
            )
        };
        if !nt_success(status) {
            return Err(status);
        }
        // SAFETY: Successful retrieval guarantees at least size_of::<T>() bytes.
        unsafe { output.cast::<T>().write_unaligned(value) };
        Ok(size_of::<T>())
    }

    pub fn output(self, minimum: usize) -> Result<*mut u8, NTSTATUS> {
        let mut output: PVOID = null_mut();
        // SAFETY: WDF validates the output buffer and returns its framework-owned address.
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfRequestRetrieveOutputBuffer,
                self.0,
                minimum,
                &mut output,
                null_mut(),
            )
        };
        nt_success(status).then_some(output.cast()).ok_or(status)
    }

    pub fn complete(self, result: Result<usize, NTSTATUS>) {
        let (status, information) = match result {
            Ok(information) => (STATUS_SUCCESS, information),
            Err(status) => (status, 0),
        };
        // SAFETY: Construction guarantees a live request; completion consumes this copy.
        unsafe {
            call_unsafe_wdf_function_binding!(
                WdfRequestCompleteWithInformation,
                self.0,
                status,
                information as u64,
            )
        };
    }
}

pub struct SpinLockGuard<'a, T> {
    lock: WDFSPINLOCK,
    value: *mut T,
    marker: PhantomData<&'a mut T>,
}

impl<'a, T> SpinLockGuard<'a, T> {
    /// # Safety
    /// `lock` must protect `value`, both must be live, and the current thread must
    /// not already hold the lock.
    pub unsafe fn acquire(lock: WDFSPINLOCK, value: &'a UnsafeCell<T>) -> Self {
        // SAFETY: The caller supplies a live, non-recursively acquired WDF spin lock.
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockAcquire, lock) };
        Self {
            lock,
            value: value.get(),
            marker: PhantomData,
        }
    }
}

impl<T> core::ops::Deref for SpinLockGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        // SAFETY: The guard holds the lock protecting this value.
        unsafe { &*self.value }
    }
}

impl<T> core::ops::DerefMut for SpinLockGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: The guard exclusively holds the lock protecting this value.
        unsafe { &mut *self.value }
    }
}

impl<T> Drop for SpinLockGuard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: The guard owns the matching acquisition.
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, self.lock) };
    }
}
