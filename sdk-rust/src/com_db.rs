//! Delegate COM name reservations and their HKLM ownership records to one elevated operation.
use crate::{
    error::{Error, ErrorKind, Result},
    installer::run_elevated,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClaimResult {
    AlreadyClaimed,
    NewlyClaimed,
}

/// Embed the helper so no writable script file is executed with elevated privileges.
fn invoke(port: u16, claim: bool) -> Result<ClaimResult> {
    let source = include_str!("ComDb.cs");
    let script = format!(
        "$ErrorActionPreference='Stop'\nAdd-Type -TypeDefinition @'\n{source}\n'@\nexit ([ComDb]::Run({port}, ${claim}))"
    );
    let encoded = STANDARD.encode(
        script
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    let args = format!("-NoLogo -NoProfile -NonInteractive -EncodedCommand {encoded}");
    match run_elevated(&args, SW_HIDE, ErrorKind::Native)? {
        0 => Ok(ClaimResult::AlreadyClaimed),
        65536 => Ok(ClaimResult::NewlyClaimed),
        1 => Err(Error::new(ErrorKind::Native, "COM database helper failed")),
        code => Err(Error::win32(ErrorKind::Native, "COM database helper", code)),
    }
}

/// Reserve only valid COM names. Zero is reserved for bulk release.
pub(crate) fn claim(port: u16) -> Result<ClaimResult> {
    if !(1..=256).contains(&port) {
        return Err(Error::new(
            ErrorKind::InvalidPort,
            "Expected COM1 through COM256",
        ));
    }
    invoke(port, true)
}

/// Undo a fresh claim if the driver could not create the device.
pub(crate) fn rollback_new_claim(port: u16) {
    if let Err(err) = release_if_owned(port) {
        eprintln!("COM{port} rollback failed: {err}");
    }
}

/// Ownership is checked by the elevated process before touching the database.
pub(crate) fn release_if_owned(port: u16) -> Result<()> {
    invoke(port, false).map(|_| ())
}

/// Release SDK-owned names after the driver removes all virtual ports.
pub(crate) fn release_all_owned() -> Result<()> {
    invoke(0, false).map(|_| ())
}
