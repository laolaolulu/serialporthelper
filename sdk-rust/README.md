# serialport-monitor

Windows x64 Rust SDK for the `com-monitor` KMDF serial-port filter.

```rust,no_run
use serialport_monitor::{Monitor, Options};

let monitor = Monitor::initialize(Options::default())?;
monitor.add_port("COM3")?;
for event in monitor.events() {
    println!("{:?}", event?);
}
# Ok::<(), serialport_monitor::Error>(())
```

Initialization installs the bundled driver with UAC only when absent, starts its
kernel service, opens `\\.\com-monitor`, and validates ABI version 1. It does not
restart existing Ports devices automatically.
