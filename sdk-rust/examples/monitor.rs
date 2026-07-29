use laolaolulu_serialport::{Options, Session};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let requested = std::env::args()
        .nth(1)
        .map(|value| value.parse::<u16>())
        .transpose()?;
    let session = Session::initialize(Options::default())?;
    let port = session.virtual_ports().create_port(requested)?;
    session.monitor().add_port(&port.name())?;
    println!(
        "Created {}; restart required: {}",
        port.name(),
        session.restart_required()
    );

    let data = session.virtual_ports().open_message_channel()?;
    data.write(port.port, b"hello from laolaolulu-serialport")?;
    for event in session.monitor().events() {
        let event = event?;
        println!(
            "#{} {} {:?} {} byte(s)",
            event.sequence,
            event.port_name,
            event.direction,
            event.payload.len(),
        );
    }
    Ok(())
}
