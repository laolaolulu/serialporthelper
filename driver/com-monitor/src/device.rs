//! PnP filter-device creation and COM-port identity tracking.

use core::sync::atomic::{AtomicU16, Ordering};

use wdk::{nt_success, println};
use wdk_sys::{
    KEY_READ, NTSTATUS, PLUGPLAY_REGKEY_DEVICE, STATUS_INVALID_PARAMETER, STATUS_SUCCESS,
    UNICODE_STRING, WDF_NO_OBJECT_ATTRIBUTES, WDF_PNPPOWER_EVENT_CALLBACKS, WDFDEVICE,
    WDFDEVICE_INIT, WDFDRIVER, WDFKEY, WDFOBJECT, call_unsafe_wdf_function_binding,
};

use crate::ring::EVENT_RING;
use crate::wdf_compat::ObjectAttributes;
use crate::wdf_context::context_type_info;
use crate::{get_filter_device_context, io};
use com_abi::monitor::{PORT_NAME_CHARS, parse_port_index};

crate::wdf_size_const!(
    WDF_PNPPOWER_EVENT_CALLBACKS_SIZE,
    WDF_PNPPOWER_EVENT_CALLBACKS
);

pub(crate) extern "C" fn evt_driver_device_add(
    _driver: WDFDRIVER,
    mut device_init: *mut WDFDEVICE_INIT,
) -> NTSTATUS {
    let Some(init) = (unsafe { device_init.as_mut() }) else {
        return STATUS_INVALID_PARAMETER;
    };

    // SAFETY: Must be called before WdfDeviceCreate for this PnP device.
    unsafe { call_unsafe_wdf_function_binding!(WdfFdoInitSetFilter, init) };

    let mut pnp_callbacks = WDF_PNPPOWER_EVENT_CALLBACKS {
        Size: WDF_PNPPOWER_EVENT_CALLBACKS_SIZE,
        EvtDeviceSelfManagedIoInit: Some(evt_self_managed_io_start),
        EvtDeviceSelfManagedIoRestart: Some(evt_self_managed_io_start),
        ..WDF_PNPPOWER_EVENT_CALLBACKS::default()
    };
    // SAFETY: init and callback configuration are valid.
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetPnpPowerEventCallbacks,
            init,
            &mut pnp_callbacks,
        );
    }

    let mut request_attributes = ObjectAttributes::new(context_type_info!(RequestContext));
    // SAFETY: Applies the request context to requests delivered to this device.
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetRequestAttributes,
            init,
            request_attributes.as_wdf(),
        );
    }

    let mut device_attributes = ObjectAttributes::new(context_type_info!(FilterDeviceContext));
    device_attributes.evt_cleanup_callback = Some(evt_filter_device_cleanup);
    let mut device: WDFDEVICE = core::ptr::null_mut();
    // SAFETY: device_init is uniquely owned by this callback.
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceCreate,
            &mut device_init,
            device_attributes.as_wdf(),
            &mut device,
        )
    };
    if !nt_success(status) {
        return status;
    }

    // SAFETY: Device was created with FilterDeviceContext.
    unsafe {
        let context = get_filter_device_context(device as WDFOBJECT);
        (*context).port_index = AtomicU16::new(0);
        refresh_port_identity(device);
    }

    let status = io::create_filter_queue(device);
    if nt_success(status) {
        println!("[com-monitor] Ports-class filter device attached");
    }
    status
}

extern "C" fn evt_self_managed_io_start(device: WDFDEVICE) -> NTSTATUS {
    // PortName can become available late for some virtual/USB serial drivers.
    unsafe { refresh_port_identity(device) };
    STATUS_SUCCESS
}

extern "C" fn evt_filter_device_cleanup(object: WDFOBJECT) {
    // SAFETY: This object was created with FilterDeviceContext.
    unsafe {
        let context = get_filter_device_context(object);
        let old = (*context).port_index.swap(0, Ordering::AcqRel);
        if old != 0 {
            EVENT_RING.update_presence(old, false);
        }
    }
}

unsafe fn refresh_port_identity(device: WDFDEVICE) {
    let new_index = unsafe { read_port_index(device) }.unwrap_or(0);
    // SAFETY: Device was created with FilterDeviceContext.
    let context = unsafe { get_filter_device_context(device as WDFOBJECT) };
    // SAFETY: Context remains valid for the device lifetime.
    let old_index = unsafe { (*context).port_index.swap(new_index, Ordering::AcqRel) };
    if old_index == new_index {
        return;
    }
    if old_index != 0 {
        // SAFETY: Ring is initialized before PnP callbacks run.
        unsafe { EVENT_RING.update_presence(old_index, false) };
    }
    if new_index != 0 {
        // SAFETY: Ring is initialized before PnP callbacks run.
        unsafe { EVENT_RING.update_presence(new_index, true) };
        println!("[com-monitor] identified COM{new_index}");
    }
}

unsafe fn read_port_index(device: WDFDEVICE) -> Option<u16> {
    let mut device_key: WDFKEY = core::ptr::null_mut();
    // SAFETY: device is live and the output key pointer is valid.
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceOpenRegistryKey,
            device,
            PLUGPLAY_REGKEY_DEVICE,
            KEY_READ,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut device_key,
        )
    };
    if !nt_success(status) {
        return None;
    }

    let mut port_index = unsafe { query_port_index(device_key) };
    if port_index.is_none() {
        let subkey_text = wide_null("Device Parameters");
        let mut subkey_name = unicode_string(&subkey_text);
        let mut parameters_key: WDFKEY = core::ptr::null_mut();
        // SAFETY: device_key is open and parameters_key is a valid output.
        let status = unsafe {
            call_unsafe_wdf_function_binding!(
                WdfRegistryOpenKey,
                device_key,
                &mut subkey_name,
                KEY_READ,
                WDF_NO_OBJECT_ATTRIBUTES,
                &mut parameters_key,
            )
        };
        if nt_success(status) {
            port_index = unsafe { query_port_index(parameters_key) };
            // SAFETY: parameters_key is no longer needed.
            unsafe { call_unsafe_wdf_function_binding!(WdfRegistryClose, parameters_key) };
        }
    }

    // SAFETY: device_key is no longer needed.
    unsafe { call_unsafe_wdf_function_binding!(WdfRegistryClose, device_key) };
    port_index
}

unsafe fn query_port_index(key: WDFKEY) -> Option<u16> {
    let value_text = wide_null("PortName");
    let mut value_name = unicode_string(&value_text);
    let mut buffer = [0u16; PORT_NAME_CHARS];
    let mut port_name = UNICODE_STRING {
        Length: 0,
        MaximumLength: (buffer.len() * 2) as u16,
        Buffer: buffer.as_mut_ptr(),
    };
    // SAFETY: parameters_key is open and port_name describes a writable buffer.
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfRegistryQueryUnicodeString,
            key,
            &mut value_name,
            core::ptr::null_mut(),
            &mut port_name,
        )
    };
    if !nt_success(status) {
        return None;
    }

    let chars = core::cmp::min(port_name.Length as usize / 2, buffer.len() - 1);
    buffer[chars] = 0;
    parse_port_index(&buffer)
}

fn wide_null(value: &str) -> [u16; 64] {
    let mut output = [0u16; 64];
    for (index, ch) in value.encode_utf16().take(output.len() - 1).enumerate() {
        output[index] = ch;
    }
    output
}

fn unicode_string(buffer: &[u16]) -> UNICODE_STRING {
    let chars = buffer
        .iter()
        .position(|ch| *ch == 0)
        .unwrap_or(buffer.len());
    UNICODE_STRING {
        Length: (chars * 2) as u16,
        MaximumLength: (buffer.len() * 2) as u16,
        Buffer: buffer.as_ptr().cast_mut(),
    }
}
