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
        "com_monitor.inf",
        "com_monitor.sys",
        "com_monitor.cat",
        "com_virtual_bus.inf",
        "com_virtual.sys",
        "com_virtual_bus.cat",
        "com_virtual_port.inf",
        "com_virtual_port.sys",
        "com_virtual_port.cat",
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
