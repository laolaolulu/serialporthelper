//! 模块职责：实现当前 Rust 模块的构建入口或示例流程。

use std::{env, fs, path::PathBuf};

// 函数 main：执行该工具或示例程序的入口流程。
fn main() {
    println!("cargo:rerun-if-changed=assets");
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    for name in [
        "install.ps1",
        "uninstall.ps1",
        "restart-ports.ps1",
        "WDRLocalTestCert.cer",
        "com_tool.inf",
        "com_tool.sys",
        "com_tool.cat",
        "com_virtual.inf",
        "com_virtual.sys",
        "com_virtual.cat",
    ] {
        // 局部变量 path：保存名称、路径或文本配置值。
        let path = PathBuf::from("assets").join(name);
        // 局部变量 metadata：保存当前处理的二进制数据或缓冲区。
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
