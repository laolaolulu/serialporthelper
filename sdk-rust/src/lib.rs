//! 模块职责：提供 Rust SDK 会话初始化与客户端入口。

#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("laolaolulu-serialport supports Windows x64 targets only");

mod com_db;
mod error;
mod event;
mod installer;
mod monitor;
mod native;
mod virtual_port;

pub use error::{Error, ErrorKind, Result};
pub use event::{Direction, Event, EventFlags};
pub use monitor::{Events, Monitor, PortStatus};
pub use virtual_port::{
    FrameChannel, MessageChannel, VirtualFrame, VirtualFrameFlags, VirtualMessage, VirtualPortInfo,
    VirtualPortState, VirtualPorts,
};

use installer::{NamedMutex, ensure_service_running, install_elevated, installation_complete};
use std::{ffi::OsStr, os::windows::ffi::OsStrExt, time::Duration};

#[derive(Debug, Clone)]
pub struct Options {
    pub initialization_timeout: Duration,
    pub service_start_timeout: Duration,
    pub monitor_read_buffer_size: usize,
    pub virtual_read_buffer_size: usize,
    pub auto_install: bool,
    pub force_reinstall: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            initialization_timeout: Duration::from_secs(30),
            service_start_timeout: Duration::from_secs(15),
            monitor_read_buffer_size: 64 * 1024,
            virtual_read_buffer_size: 64 * 1024,
            auto_install: true,
            force_reinstall: false,
        }
    }
}

pub struct Session {
    monitor: Monitor,
    virtual_ports: VirtualPorts,
    installation_changed: bool,
    restart_required: bool,
}

impl Session {
    pub fn initialize(options: Options) -> Result<Self> {
        let _guard = NamedMutex::acquire(
            r"Global\laolaolulu.serialport.Initialize",
            options.initialization_timeout,
        )?;
        let mut installation_changed = false;
        let mut restart_required = false;
        if !installation_complete()? || options.force_reinstall {
            if !options.auto_install {
                return Err(Error::new(
                    ErrorKind::NotInstalled,
                    "the complete laolaolulu.serialport driver suite is not installed",
                ));
            }
            let exit_code = install_elevated(options.force_reinstall)?;
            if exit_code == 1223 {
                return Err(Error::new(
                    ErrorKind::ElevationCancelled,
                    "Installation cancelled",
                ));
            }
            if exit_code == 3010 && !installation_complete()? {
                return Err(Error::new(
                    ErrorKind::RebootRequired,
                    "Restart Windows to continue installation",
                ));
            }
            if exit_code == 3011 {
                return Err(Error::new(
                    ErrorKind::TestSigningRequired,
                    "Run install.cmd to enable Test Signing, restart Windows, then run install.cmd again",
                ));
            }
            if exit_code != 0 && exit_code != 3010 {
                return Err(Error::new(
                    ErrorKind::InstallFailed,
                    format!("unified driver installer exited with code {exit_code}"),
                ));
            }
            installation_changed = true;
            restart_required = exit_code == 3010;
            if !installation_complete()? {
                return Err(Error::new(
                    ErrorKind::InstallFailed,
                    "installer exited without producing a complete driver suite",
                ));
            }
        }

        ensure_service_running(options.service_start_timeout)?;
        let monitor = Monitor::open(options.monitor_read_buffer_size)?;
        let virtual_ports = match VirtualPorts::open(options.virtual_read_buffer_size) {
            Ok(value) => value,
            Err(error) => {
                drop(monitor);
                return Err(error);
            }
        };
        Ok(Self {
            monitor,
            virtual_ports,
            installation_changed,
            restart_required,
        })
    }

    pub fn monitor(&self) -> &Monitor {
        &self.monitor
    }

    pub fn virtual_ports(&self) -> &VirtualPorts {
        &self.virtual_ports
    }

    pub fn installation_changed(&self) -> bool {
        self.installation_changed
    }

    pub fn restart_required(&self) -> bool {
        self.restart_required
    }
}

pub(crate) fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain(Some(0)).collect()
}

pub(crate) fn read_utf16(bytes: &[u8]) -> Result<String> {
    if !bytes.len().is_multiple_of(2) {
        return Err(Error::new(ErrorKind::Protocol, "unaligned UTF-16 field"));
    }
    let words: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|value| *value != 0)
        .collect();
    String::from_utf16(&words).map_err(|_| Error::new(ErrorKind::Protocol, "invalid UTF-16 field"))
}
