use serialport_monitor::{Monitor, Options};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let monitor = Monitor::initialize(Options::default())?;
    monitor.add_port("COM3")?;

    for event in monitor.events() {
        let event = event?;
        println!(
            "{} {:?} {} byte(s)",
            event.port_name,
            event.direction,
            event.payload.len()
        );
    }
    Ok(())
}
