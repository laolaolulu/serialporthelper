//! Small layout-compatible helpers for WDF object contexts.

use core::ffi::{c_char, c_void};
use core::ptr::null_mut;

use wdk_sys::{
    PCWDF_OBJECT_CONTEXT_TYPE_INFO, PFN_GET_UNIQUE_CONTEXT_TYPE, PFN_WDF_OBJECT_CONTEXT_CLEANUP,
    PFN_WDF_OBJECT_CONTEXT_DESTROY, ULONG, WDFOBJECT,
};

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

unsafe impl Sync for ContextTypeInfo {}

impl ContextTypeInfo {
    pub const fn new(
        context_name: *const c_char,
        context_size: usize,
        unique_type: PCWDF_OBJECT_CONTEXT_TYPE_INFO,
    ) -> Self {
        Self {
            size: core::mem::size_of::<Self>() as ULONG,
            context_name,
            context_size,
            unique_type,
            evt_driver_get_unique_context_type: None,
        }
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
            size: core::mem::size_of::<Self>() as ULONG,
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
