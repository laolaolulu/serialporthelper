use serialport_monitor::{Monitor, Options};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "COM4".to_owned())
        .to_uppercase();
    let monitor = Monitor::initialize(Options::default())?;
    monitor.add_port(&port)?;
    println!("Monitoring {port} with the Rust SDK. Ctrl+C to stop.");

    for event in monitor.events() {
        let event = event?;
        let hex = event
            .payload
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        let ascii: String = event
            .payload
            .iter()
            .map(|byte| {
                if byte.is_ascii_graphic() || *byte == b' ' {
                    char::from(*byte)
                } else {
                    '.'
                }
            })
            .collect();
        println!(
            "#{} {} {:?} {}/{} byte(s) pid={} status=0x{:08X}\n  HEX: {}\n  ASCII: {}",
            event.sequence,
            event.port_name,
            event.direction,
            event.payload.len(),
            event.original_size,
            event.process_id,
            event.status as u32,
            hex,
            ascii,
        );
    }
    Ok(())
}
