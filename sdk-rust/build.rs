use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    for name in [
        "install.ps1",
        "com_monitor.inf",
        "com_monitor.sys",
        "com_monitor.cat",
    ] {
        let path = PathBuf::from("assets").join(name);
        let metadata = fs::metadata(&path)
            .unwrap_or_else(|_| panic!("required embedded driver asset is missing: {}", path.display()));
        assert!(metadata.len() != 0, "driver asset is empty: {}", path.display());
    }
}
