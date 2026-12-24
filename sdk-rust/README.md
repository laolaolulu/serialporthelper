# laolaolulu.serialport Rust SDK 使用说明

`laolaolulu.serialport` 的 Rust crate 名称为 `laolaolulu-serialport`，代码导入名为
`laolaolulu_serialport`。该 SDK 面向 Windows x64，封装 `com-tool` 监控/虚拟总线驱动
和 `com-virtual` 虚拟串口功能驱动，支持自动检查和安装整套驱动、监控 COM 口，以及创建、
收发和删除动态虚拟串口。

## 1. 运行环境和依赖

- Windows 10 1903 或更高版本，x64。
- Rust MSVC 目标 `x86_64-pc-windows-msvc`。
- 当前驱动使用测试签名；首次安装时会检查 Windows 测试签名模式。
- 自动安装会弹出一次 UAC 管理员授权窗口。

```toml
[dependencies]
laolaolulu-serialport = "0.1.0"
```

该 crate 只支持 Windows x64，其他目标会在编译期报错。

## 2. 初始化 Session 和自动安装驱动

所有 API 从 `Session` 开始。`Session` 离开作用域时会自动释放底层句柄。

```rust,no_run
use laolaolulu_serialport::{Options, Session};
use std::time::Duration;

let options = Options {
    // 驱动未完整安装时自动运行内置安装脚本
    auto_install: true,

    // 等待其他进程完成 SDK 初始化
    initialization_timeout: Duration::from_secs(30),

    // 等待 com-tool 服务启动
    service_start_timeout: Duration::from_secs(15),

    ..Options::default()
};

// 初始化时检查两个驱动包，缺失或不完整时弹出 UAC 并自动安装
let session = Session::initialize(options)?;

println!("本次是否修改安装：{}", session.installation_changed());
println!("是否需要重启：{}", session.restart_required());
# Ok::<(), laolaolulu_serialport::Error>(())
```

初始化依次验证 Windows x64、获取系统级初始化锁、检查 `com-tool` 服务/Ports Upper Filter/虚拟根总线、按需运行内置 `install.ps1`、复查安装完整性、启动服务并打开两个驱动客户端。

安装脚本返回 `3010` 时 Session 仍会创建，但 `restart_required()` 为 `true`。此时应尽快重启 Windows，使监控过滤器附加到已经存在的物理串口。

### 2.1 Options

| 字段 | 默认值 | 说明 |
|---|---:|---|
| `initialization_timeout` | 30 秒 | 等待系统级初始化锁。 |
| `service_start_timeout` | 15 秒 | 等待 `com-tool` 服务启动。 |
| `monitor_read_buffer_size` | 64 KiB | 监控事件读取缓冲区，至少 112 字节。 |
| `virtual_read_buffer_size` | 64 KiB | 虚拟数据缓冲区，必须能容纳一个最大帧。 |
| `auto_install` | `true` | 驱动不完整时是否自动安装。 |
| `force_reinstall` | `false` | 是否强制重装完整驱动套件。 |

禁止自动安装：

```rust,no_run
use laolaolulu_serialport::{ErrorKind, Options, Session};

let result = Session::initialize(Options {
    // 只检查，不运行安装脚本
    auto_install: false,
    ..Options::default()
});

if let Err(error) = result {
    if error.kind() == ErrorKind::NotInstalled {
        eprintln!("串口驱动套件尚未完整安装");
    }
}
```

> 测试签名驱动在普通模式下会提示是否启用测试模式。确认后初始化返回 RebootRequired，重启并登录管理员账户后继续安装。完成后请重新初始化 SDK。无人值守程序请关闭自动安装并预先部署驱动。

## 3. 串口监控

通过 `session.monitor()` 使用监控功能。端口必须是 `COM1` 到 `COM256` 的规范名称；名称不区分大小写，但 `COM03` 等非规范形式无效。

监控名单只在本次驱动加载期间有效。可以添加暂时不存在的端口，该端口以后出现时会自动开始采集。

### 3.1 添加、查询和删除监控端口

```rust,no_run
use laolaolulu_serialport::{Options, Session};

let session = Session::initialize(Options::default())?;

// 添加要监控的串口
session.monitor().add_port("COM3")?;

// 查询当前配置的监控名单
for port in session.monitor().query_ports()? {
    println!(
        "{}，设备存在：{}，正在监控：{}",
        port.name, port.present, port.monitoring
    );
}

// 删除某个正在监控的串口
session.monitor().remove_port("COM3")?;
# Ok::<(), laolaolulu_serialport::Error>(())
```

`PortStatus`：

- `name`：规范化端口名。
- `present`：设备当前是否存在。
- `monitoring`：过滤器当前是否已附加并采集数据。

### 3.2 读取监控数据

阻塞读取一条事件：

```rust,no_run
use laolaolulu_serialport::{Direction, Options, Session};

let session = Session::initialize(Options::default())?;
session.monitor().add_port("COM3")?;

// 没有数据时一直等待
let event = session.monitor().read_event()?;
let direction = match event.direction {
    Direction::Transmit => "应用写入串口（TX）",
    Direction::Receive => "应用从串口读到数据（RX）",
};

println!(
    "#{} {} {} {:02X?}",
    event.sequence, event.port_name, direction, event.payload
);
# Ok::<(), laolaolulu_serialport::Error>(())
```

带超时读取：

```rust,no_run
use laolaolulu_serialport::{ErrorKind, Options, Session};
use std::time::Duration;

let session = Session::initialize(Options::default())?;

match session
    .monitor()
    .read_event_timeout(Duration::from_secs(5))
{
    Ok(event) => println!("收到 {} 字节", event.payload.len()),
    Err(error) if error.kind() == ErrorKind::Timeout => {
        println!("5 秒内没有监控事件");
    }
    Err(error) => return Err(error),
}
# Ok::<(), laolaolulu_serialport::Error>(())
```

持续读取：

```rust,no_run
use laolaolulu_serialport::{EventFlags, Options, Session};

let session = Session::initialize(Options::default())?;
session.monitor().add_port("COM3")?;

// events() 是无限迭代器，发生错误时由循环体决定是否退出
for result in session.monitor().events() {
    let event = result?;
    println!("{} {:02X?}", event.port_name, event.payload);

    if event.flags.contains(EventFlags::TRUNCATED) {
        // 单事件最多保存 4096 字节，original_size 是原始长度
        println!("事件已截断，原始长度：{}", event.original_size);
    }

    if event.flags.contains(EventFlags::READER_OVERFLOW) {
        // 读取者太慢，环形缓冲区中的旧事件已被覆盖
        println!("监控读取发生溢出，事件序列可能不连续");
    }
}
# Ok::<(), laolaolulu_serialport::Error>(())
```

需要从其他线程取消阻塞读取时：

```rust,no_run
use laolaolulu_serialport::{Options, Session};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

let session = Session::initialize(Options::default())?;
let cancelled = AtomicBool::new(false);

// 其他线程可将 cancelled 设置为 true；这里每 50 ms 检查一次
let event = session.monitor().read_event_cancellable(
    Some(Duration::from_secs(30)),
    &cancelled,
)?;
# Ok::<(), laolaolulu_serialport::Error>(())
```

`Event` 包含 `sequence`、`timestamp_qpc`、`process_id`、`direction`、`status`、`flags`、`original_size`、`port_name` 和 `payload`。

## 4. 虚拟串口

虚拟端口不持久化。驱动重载或 Windows 重启后列表为空，应用需要重新创建。

### 4.1 添加虚拟串口

```rust,no_run
use laolaolulu_serialport::{Options, Session};

let session = Session::initialize(Options::default())?;

// None 表示自动选择 COM1 到 COM256 中的可用编号
let automatic = session.virtual_ports().create_port(None)?;

// Some(20) 表示明确请求 COM20
let requested = session.virtual_ports().create_port(Some(20))?;

println!("已创建 {} 和 {}", automatic.name(), requested.name());
# Ok::<(), laolaolulu_serialport::Error>(())
```

创建端口时 SDK 通过 `msports.dll`（`ComDB`）协调端口占号与失败回滚，与 .NET SDK 保持一致；`PortName`、`FriendlyName`、`\DosDevices\COMn` 和 `SERIALCOMM` 均由 `com_virtual.sys` 驱动在内核直接维护。

### 4.2 查询已创建的虚拟串口

```rust,no_run
use laolaolulu_serialport::{Options, Session};

let session = Session::initialize(Options::default())?;

for port in session.virtual_ports().query_ports()? {
    println!(
        "{}，状态：{:?}，已打开：{}，等待 COM 读取：{} 字节，等待 SDK 读取：{} 字节",
        port.name(),
        port.state,
        port.is_open,
        port.rx_queued,
        port.tx_queued,
    );
}
# Ok::<(), laolaolulu_serialport::Error>(())
```

`VirtualPortInfo` 的 `rx_queued` 表示 SDK 已注入、等待串口应用读取的数据量；`tx_queued` 表示串口应用已写入、等待 SDK 数据通道读取的数据量。

### 4.3 打开数据通道

数据通道在整个系统范围内只能由一个进程、一个通道独占。重复打开返回 `ErrorKind::DataChannelInUse`。

```rust,no_run
use laolaolulu_serialport::{Options, Session};

let session = Session::initialize(Options::default())?;

// 推荐消息通道：自动按 WriteId 重组一次完整的 COM 写入
let channel = session.virtual_ports().open_message_channel()?;
# Ok::<(), laolaolulu_serialport::Error>(())
```

只在需要处理底层分片时使用 `open_frame_channel()`。帧通道和消息通道不能同时打开。

### 4.4 读取虚拟串口数据

“读取”是读取其他串口应用写入虚拟 COM 的数据：

```rust,no_run
use laolaolulu_serialport::{Options, Session};
use std::time::Duration;

let session = Session::initialize(Options::default())?;
let port = session.virtual_ports().create_port(None)?;
let channel = session.virtual_ports().open_message_channel()?;

println!("请使用串口程序向 {} 写入数据", port.name());

// 按一次 COM 写请求返回完整消息，10 秒没有数据则返回 Timeout
let message = channel.read_message_timeout(Duration::from_secs(10))?;
println!(
    "COM{}，WriteId={}，数据={:02X?}",
    message.port, message.write_id, message.payload
);
# Ok::<(), laolaolulu_serialport::Error>(())
```

读取原始帧：

```rust,no_run
use laolaolulu_serialport::{Options, Session};

let session = Session::initialize(Options::default())?;
let channel = session.virtual_ports().open_frame_channel()?;

// 可通过 write_id、sequence 和 flags 自行重组分片
let frame = channel.read_frame()?;
println!(
    "COM{}，WriteId={}，Flags=0x{:X}",
    frame.port,
    frame.write_id,
    frame.flags.bits()
);
# Ok::<(), laolaolulu_serialport::Error>(())
```

### 4.5 发送数据给虚拟串口

“发送”是向虚拟 COM 的接收队列注入数据，使打开该 COM 的普通串口应用能够读取：

```rust,no_run
use laolaolulu_serialport::{Options, Session};

let session = Session::initialize(Options::default())?;
let port = session.virtual_ports().create_port(Some(20))?;
let channel = session.virtual_ports().open_message_channel()?;

// 普通串口程序可从 COM20 读取到这些字节
channel.write(port.port, "你好，虚拟串口".as_bytes())?;
# Ok::<(), laolaolulu_serialport::Error>(())
```

可使用 `write_timeout` 设置超时，或使用 `write_cancellable` 配合 `AtomicBool` 取消。SDK 自动分片并为同一次发送分配统一的 `WriteId`。

### 4.6 删除虚拟串口

```rust,no_run
use laolaolulu_serialport::{Options, Session};

let session = Session::initialize(Options::default())?;
let port = session.virtual_ports().create_port(None)?;

// Some(port) 删除指定虚拟端口并释放其 ComDB 占号
session.virtual_ports().remove_port(Some(port.port))?;

// None 向驱动发送 port = 0，原子删除全部虚拟串口并释放所有已登记的 ComDB 占号
session.virtual_ports().remove_port(None)?;
# Ok::<(), laolaolulu_serialport::Error>(())
```

## 5. 完整示例

```rust,no_run
use laolaolulu_serialport::{Direction, ErrorKind, Options, Session};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 初始化并自动检查/安装 com-tool 和 com-virtual
    let session = Session::initialize(Options::default())?;

    if session.restart_required() {
        println!("建议重启 Windows，使监控过滤器附加到已有物理串口");
    }

    // 自动创建一个空闲的虚拟串口
    let port = session.virtual_ports().create_port(None)?;
    println!("已创建 {}", port.name());

    // 把虚拟端口加入监控名单
    session.monitor().add_port(&port.name())?;

    // 查询当前监控名单
    for status in session.monitor().query_ports()? {
        println!(
            "监控项 {}：存在={}，活动={}",
            status.name, status.present, status.monitoring
        );
    }

    // 打开系统级唯一的消息数据通道
    let channel = session.virtual_ports().open_message_channel()?;

    // 向虚拟 COM 注入数据，普通串口程序可以读取
    channel.write(port.port, b"data from SDK")?;

    println!("请使用串口程序向 {} 写入数据", port.name());
    match channel.read_message_timeout(Duration::from_secs(30)) {
        Ok(message) => println!("SDK 收到：{:02X?}", message.payload),
        Err(error) if error.kind() == ErrorKind::Timeout => {
            println!("30 秒内没有收到串口程序写入的数据");
        }
        Err(error) => return Err(error.into()),
    }

    // 读取一条监控事件
    let event = session
        .monitor()
        .read_event_timeout(Duration::from_secs(5))?;
    let direction = match event.direction {
        Direction::Transmit => "TX",
        Direction::Receive => "RX",
    };
    println!(
        "监控事件：{} {} {:02X?}",
        event.port_name, direction, event.payload
    );

    // 先停止监控，再删除动态虚拟端口
    session.monitor().remove_port(&port.name())?;
    session.virtual_ports().remove_port(Some(port.port))?;
    Ok(())
}
```

## 6. 错误处理

所有 SDK API 返回 `laolaolulu_serialport::Result<T>`。使用 `Error::kind()` 做稳定的分支判断，使用 `win32_code()` 获取可选底层错误码。

```rust,no_run
use laolaolulu_serialport::{ErrorKind, Options, Session};

match Session::initialize(Options::default()) {
    Ok(session) => println!(
        "初始化成功，需要重启：{}",
        session.restart_required()
    ),
    Err(error) => {
        match error.kind() {
            ErrorKind::ElevationCancelled => eprintln!("用户取消了 UAC 授权"),
            ErrorKind::TestSigningRequired => {
                eprintln!("Windows 尚未以测试签名模式启动")
            }
            ErrorKind::DataChannelInUse => {
                eprintln!("虚拟数据通道已被其他进程占用")
            }
            _ => eprintln!(
                "SDK 错误：{}，Win32={:?}",
                error,
                error.win32_code()
            ),
        }
    }
}
```

常见 `ErrorKind` 包括 `NotInstalled`、`ElevationCancelled`、`TestSigningRequired`、`RebootRequired`、`InstallFailed`、`ServiceStartFailed`、`DeviceOpenFailed`、`InvalidPort`、`DataChannelInUse`、`Protocol`、`Cancelled`、`Timeout` 和 `Native`。

## 7. 并发、资源和数据说明

- `Session`、`Monitor`、`VirtualPorts` 和数据通道都通过 `Drop` 自动释放句柄。
- 推荐每个进程只创建一个 Session，并只运行一个监控读取循环。
- 虚拟数据通道是系统级单实例，应打开一次并复用。
- `Monitor` 和虚拟数据通道内部对待处理帧使用互斥保护，可在线程间共享引用。
- 单个监控事件最多保存 4096 字节；超出时检查 `EventFlags::TRUNCATED` 和 `original_size`。
- 虚拟端口容量不足时 I/O 等待，不会静默丢弃。
- 监控名单和虚拟端口列表都不会跨驱动重载或系统重启持久化。
