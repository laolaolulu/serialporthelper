//! 模块职责：封装多个 KMDF 驱动共用的请求缓冲区、对象上下文和自旋锁操作。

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

// 常量或全局状态 EXECUTION_LEVEL_INHERIT：保存当前处理步骤所需的中间值。
const EXECUTION_LEVEL_INHERIT: i32 = 1;
// 常量或全局状态 SYNCHRONIZATION_SCOPE_INHERIT：保存当前处理步骤所需的中间值。
const SYNCHRONIZATION_SCOPE_INHERIT: i32 = 1;

#[repr(C)]
#[derive(Copy, Clone)]
// 结构体 ContextTypeInfo：集中表达该模块中的相关数据和行为。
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
    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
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
// 结构体 TypeInfo：集中表达该模块中的相关数据和行为。
pub struct TypeInfo(ContextTypeInfo);

impl TypeInfo {
    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
    pub const fn new(inner: ContextTypeInfo) -> Self {
        Self(inner)
    }

    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
    pub const fn unique_type(&self) -> PCWDF_OBJECT_CONTEXT_TYPE_INFO {
        self.0.unique_type
    }
}

#[repr(C)]
#[derive(Copy, Clone)]
// 结构体 ObjectAttributes：集中表达该模块中的相关数据和行为。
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
    // 常量或全局状态 fn：保存当前处理步骤所需的中间值。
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

    // 函数 as_wdf：封装对应处理步骤，并集中管理其状态与错误边界。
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
            // 宏生成类型信息：保存指定 WDF 上下文的名称、大小和唯一类型地址。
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
            // 宏生成函数 $getter：从有效 WDF 对象句柄取得指定类型的上下文指针。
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
// 结构体 Request：集中表达该模块中的相关数据和行为。
pub struct Request(WDFREQUEST);

impl Request {
    /// # Safety
    /// `request` must remain live for every operation performed through this value.
    // 常量或全局状态 unsafe：保存当前处理步骤所需的中间值。
    pub const unsafe fn from_raw(request: WDFREQUEST) -> Self {
        Self(request)
    }

    // 函数 input：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn input<T: Copy>(self) -> Result<T, NTSTATUS> {
        // 局部变量 input：保存当前处理的二进制数据或缓冲区。
        let mut input: PVOID = null_mut();
        // SAFETY: WDF validates that the request owns a readable buffer of this size.
        // 局部变量 status：保存操作返回的状态码或结果。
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

    // 函数 write：编码或写入目标数据结构。
    pub fn write<T: Copy>(self, value: T) -> Result<usize, NTSTATUS> {
        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        let mut output: PVOID = null_mut();
        // SAFETY: WDF validates that the request owns a writable buffer of this size.
        // 局部变量 status：保存操作返回的状态码或结果。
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

    // 函数 output：封装对应处理步骤，并集中管理其状态与错误边界。
    pub fn output(self, minimum: usize) -> Result<*mut u8, NTSTATUS> {
        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        let mut output: PVOID = null_mut();
        // SAFETY: WDF validates the output buffer and returns its framework-owned address.
        // 局部变量 status：保存操作返回的状态码或结果。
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

    // 函数 complete：完成挂起操作并回传状态和结果长度。
    pub fn complete(self, result: Result<usize, NTSTATUS>) {
        // 局部变量 status、information：分别保存本次解构得到的关联结果。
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

// 结构体 SpinLockGuard：集中表达该模块中的相关数据和行为。
pub struct SpinLockGuard<'a, T> {
    lock: WDFSPINLOCK,
    value: *mut T,
    marker: PhantomData<&'a mut T>,
}

impl<'a, T> SpinLockGuard<'a, T> {
    /// # Safety
    /// `lock` must protect `value`, both must be live, and the current thread must
    /// not already hold the lock.
    // 函数 acquire：获取资源所有权并防止并发冲突。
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
    // 类型别名 Target：集中表达该模块中的相关数据和行为。
    type Target = T;

    // 函数 deref：封装对应处理步骤，并集中管理其状态与错误边界。
    fn deref(&self) -> &Self::Target {
        // SAFETY: The guard holds the lock protecting this value.
        unsafe { &*self.value }
    }
}

impl<T> core::ops::DerefMut for SpinLockGuard<'_, T> {
    // 函数 deref_mut：封装对应处理步骤，并集中管理其状态与错误边界。
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: The guard exclusively holds the lock protecting this value.
        unsafe { &mut *self.value }
    }
}

impl<T> Drop for SpinLockGuard<'_, T> {
    // 函数 drop：释放持有的句柄、内存或同步资源。
    fn drop(&mut self) {
        // SAFETY: The guard owns the matching acquisition.
        unsafe { call_unsafe_wdf_function_binding!(WdfSpinLockRelease, self.lock) };
    }
}


// 函数 wide_null：将 Rust 字符串转为固定容量 NUL 结尾 UTF-16 数组。
pub fn wide_null(value: &str) -> [u16; 64] {
    let mut output = [0u16; 64];
    for (index, ch) in value.encode_utf16().take(output.len() - 1).enumerate() {
        output[index] = ch;
    }
    output
}

// 函数 unicode_string：在现有 UTF-16 缓冲区上构建借用的 UNICODE_STRING。
pub fn unicode_string(buffer: &[u16]) -> wdk_sys::UNICODE_STRING {
    let chars = buffer
        .iter()
        .position(|ch| *ch == 0)
        .unwrap_or(buffer.len());
    wdk_sys::UNICODE_STRING {
        Length: (chars * 2) as u16,
        MaximumLength: (buffer.len() * 2) as u16,
        Buffer: buffer.as_ptr().cast_mut(),
    }
}

// 函数 complete_request：以指定状态和返回长度完成 WDF 请求。
pub fn complete_request(request: wdk_sys::WDFREQUEST, status: wdk_sys::NTSTATUS, information: usize) {
    unsafe {
        wdk_sys::call_unsafe_wdf_function_binding!(
            WdfRequestCompleteWithInformation,
            request,
            status,
            information as u64,
        );
    }
}

// 函数 copy_wide：将 Rust 字符串复制到固定容量 UTF-16 缓冲区，预留 NUL 空间。
pub fn copy_wide<const N: usize>(output: &mut [u16; N], value: &str) {
    for (index, ch) in value.encode_utf16().take(N - 1).enumerate() {
        output[index] = ch;
    }
}

// 函数 append_wide：向 NUL 结尾的缓冲区末尾追加固定大小 UTF-16 片段。
pub fn append_wide<const N: usize, const M: usize>(output: &mut [u16; N], value: &[u16; M]) {
    let mut cursor = output.iter().position(|ch| *ch == 0).unwrap_or(N);
    for &ch in value {
        if ch == 0 || cursor == N - 1 {
            break;
        }
        output[cursor] = ch;
        cursor += 1;
    }
}
