//! 检查嵌入式驱动资源文件是否存在且非空。

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    for name in [
        "install.ps1",
        "uninstall.ps1",
        "WDRLocalTestCert.cer",
        "com_tool.inf",
        "com_tool.sys",
        "com_tool.cat",
        "com_virtual.inf",
        "com_virtual.sys",
        "com_virtual.cat",
    ] {
        let path = PathBuf::from("assets").join(name);
        let metadata = fs::metadata(&path).unwrap_or_else(|_| {
            panic!(
                "required embedded driver asset is missing: {} (run `cd driver && cargo make sign-test` first)",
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
