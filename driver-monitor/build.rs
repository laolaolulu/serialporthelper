// Copyright (c) 2026 laolaolulu.
// License: MIT OR Apache-2.0

//! Configures Cargo to link a KMDF driver binary with the Windows Driver Kit.

fn main() -> Result<(), wdk_build::ConfigError> {
    wdk_build::configure_wdk_binary_build()
}
