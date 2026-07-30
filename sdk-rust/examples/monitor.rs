//! 模块职责：实现当前 Rust 模块的构建入口或示例流程。

use laolaolulu_serialport::{Options, Session};

// 函数 main：执行该工具或示例程序的入口流程。
fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 局部变量 requested：保存当前处理步骤所需的中间值。
    let requested = std::env::args()
        .nth(1)
        .map(|value| value.parse::<u16>())
        .transpose()?;
    // 局部变量 session：保存当前处理步骤所需的中间值。
    let session = Session::initialize(Options::default())?;
    // 局部变量 port：保存当前对象的编号、位置或唯一标识。
    let port = session.virtual_ports().create_port(requested)?;
    session.monitor().add_port(&port.name())?;
    println!(
        "Created {}; restart required: {}",
        port.name(),
        session.restart_required()
    );

    // 局部变量 data：保存当前处理的二进制数据或缓冲区。
    let data = session.virtual_ports().open_message_channel()?;
    data.write(port.port, b"hello from laolaolulu-serialport")?;
    for event in session.monitor().events() {
        // 局部变量 event：保存对应的系统资源或同步对象句柄。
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
