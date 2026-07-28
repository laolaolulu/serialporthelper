use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    for name in [
        "install.ps1",
        "uninstall.ps1",
        "restart-ports.ps1",
        "driver-test.cer",
        "drivers/monitor/com_monitor.inf",
        "drivers/monitor/com_monitor.sys",
        "drivers/monitor/com_monitor.cat",
        "drivers/virtual/com_virtual_bus.inf",
        "drivers/virtual/com_virtual.sys",
        "drivers/virtual/com_virtual_bus.cat",
        "drivers/virtual/com_virtual_port.inf",
        "drivers/virtual/com_virtual_port.sys",
        "drivers/virtual/com_virtual_port.cat",
    ] {
        let path = PathBuf::from("assets").join(name);
        let metadata = fs::metadata(&path).unwrap_or_else(|_| {
            panic!(
                "required embedded driver asset is missing: {}",
                path.display()
            )
        });
        assert!(
            metadata.len() != 0,
            "driver asset is empty: {}",
            path.display()
        );
    }
}
