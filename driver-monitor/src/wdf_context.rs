//! WDF typed-context declaration helpers.

use wdk_sys::PCWDF_OBJECT_CONTEXT_TYPE_INFO;

#[repr(transparent)]
pub struct TypeInfo(crate::wdf_compat::ContextTypeInfo);

impl TypeInfo {
    pub const fn new(inner: crate::wdf_compat::ContextTypeInfo) -> Self {
        Self(inner)
    }

    pub const fn unique_type(&self) -> PCWDF_OBJECT_CONTEXT_TYPE_INFO {
        self.0.unique_type
    }
}

macro_rules! context_type_info {
    ($context_type:ident) => {
        paste::paste! {
            crate::[<WDF_ $context_type:snake:upper _TYPE_INFO>].unique_type()
        }
    };
}

pub(crate) use context_type_info;

macro_rules! declare_context_type_with_name {
    ($context_type:ident, $casting_function:ident) => {
        paste::paste! {
            #[unsafe(link_section = ".data")]
            pub static [<WDF_ $context_type:snake:upper _TYPE_INFO>]:
                crate::wdf_context::TypeInfo = crate::wdf_context::TypeInfo::new(
                    crate::wdf_compat::ContextTypeInfo::new(
                        concat!(stringify!($context_type), '\0').as_bytes().as_ptr().cast(),
                        core::mem::size_of::<$context_type>(),
                        core::ptr::addr_of!([<WDF_ $context_type:snake:upper _TYPE_INFO>]).cast(),
                    )
                );

            pub unsafe fn $casting_function(
                handle: wdk_sys::WDFOBJECT,
            ) -> *mut $context_type {
                // SAFETY: Callers supply an object created with this context type.
                unsafe {
                    wdk_sys::call_unsafe_wdf_function_binding!(
                        WdfObjectGetTypedContextWorker,
                        handle,
                        crate::wdf_context::context_type_info!($context_type),
                    )
                    .cast()
                }
            }
        }
    };
}

pub(crate) use declare_context_type_with_name;

macro_rules! declare_context_type {
    ($context_type:ident) => {
        paste::paste! {
            crate::wdf_context::declare_context_type_with_name!(
                $context_type,
                [<get_ $context_type:snake>]
            );
        }
    };
}

pub(crate) use declare_context_type;
