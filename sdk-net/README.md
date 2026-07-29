# SerialPort.Helper

Windows 10 1903+ x64、.NET 8 统一串口 SDK，同时封装 `com-tool` 监控/虚拟
总线驱动和 `com-virtual` 虚拟串口功能驱动。

```csharp
using SerialPort.Helper;

await using var session = await SerialPortHelperSession.InitializeAsync();
var port = session.VirtualPorts.CreatePort();
session.Monitor.AddPort(port.Name);

await using var channel = session.VirtualPorts.OpenMessageChannel();
await channel.WriteAsync(port.Port, "hello"u8.ToArray());

await foreach (var item in session.Monitor.ReadEventsAsync())
    Console.WriteLine($"{item.PortName} {item.Direction} {item.Payload.Length}");
```

初始化会检查整套驱动，缺失或部分安装时通过一次 UAC 请求运行统一安装器。测试签名证书
只在其与全部驱动目录签名者一致时自动导入本机 Root 和 TrustedPublisher。若
`RestartRequired` 为 `true`，应尽快重启 Windows，让监控过滤器附加到已有物理串口。

`VirtualPorts.CreatePort(null)` 自动选择 COM1–COM256 中的空闲编号，也可传入显式编号。
数据控制通道为系统范围内单实例；`OpenFrameChannel` 返回驱动原始帧，
`OpenMessageChannel` 按 WriteId 重组完整 COM 写入。
