# serialport-helper

Windows 10 1903+ x64 统一 Rust SDK，同时封装 `com-monitor` 串口监控过滤驱动和
`com-virtual` 动态虚拟串口驱动。

```rust,no_run
use serialport_helper::{Options, Session};

let session = Session::initialize(Options::default())?;
let port = session.virtual_ports().create_port(None)?;
session.monitor().add_port(&port.name())?;
let channel = session.virtual_ports().open_message_channel()?;
channel.write(port.port, b"hello")?;
# Ok::<(), serialport_helper::Error>(())
```

初始化会检查并通过一次 UAC 请求安装整套驱动。`restart_required()` 为 `true` 时应重启
Windows，让监控过滤器附加到已有物理串口。虚拟数据通道为系统范围单实例；可选择返回原始
驱动帧的 `open_frame_channel`，或按 WriteId 重组完整 COM 写入的
`open_message_channel`。
