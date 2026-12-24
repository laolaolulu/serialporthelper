# laolaolulu.serialport .NET SDK 使用说明

`laolaolulu.serialport` 的 .NET 包和 C# 命名空间为 `Laolaolulu.SerialPort`。
该 SDK 面向 Windows x64，封装以下两个驱动包：

- `com-tool`：提供串口监控和虚拟串口总线。
- `com-virtual`：提供虚拟串口功能。

SDK 支持检查并自动安装驱动、监控物理或虚拟 COM 口、动态创建和删除虚拟串口，以及在应用程序与虚拟串口之间收发数据。

## 1. 运行环境

- Windows 10 1903 或更高版本，x64。
- .NET 8，应用程序目标框架应为 `net8.0-windows`，平台应为 x64。
- 当前驱动使用测试签名；首次安装时会检查 Windows 测试签名模式。
- 初始化时如需安装驱动，会弹出一次 UAC 管理员授权窗口。

项目引用示例：

```xml
<PropertyGroup>
  <TargetFramework>net8.0-windows</TargetFramework>
  <PlatformTarget>x64</PlatformTarget>
</PropertyGroup>

<ItemGroup>
  <PackageReference Include="Laolaolulu.SerialPort" Version="0.1.0" />
</ItemGroup>
```

## 2. 初始化 Session 和自动安装驱动

所有功能都从 `SerialPortHelperSession` 开始。推荐在程序生命周期内只创建一个 Session，并使用 `await using` 释放资源。

```csharp
using Laolaolulu.SerialPort;

var options = new SerialPortHelperOptions
{
    // 驱动未完整安装时自动执行内置安装脚本
    AutoInstall = true,

    // 等待其他进程完成 SDK 初始化的最长时间
    InitializationTimeout = TimeSpan.FromSeconds(30),

    // 等待 com-tool 服务启动的最长时间
    ServiceStartTimeout = TimeSpan.FromSeconds(15),
};

// 初始化时自动检查两个驱动包；缺失或安装不完整时弹出 UAC 并自动安装
await using var session =
    await SerialPortHelperSession.InitializeAsync(options);

Console.WriteLine($"本次是否修改了驱动安装：{session.InstallationChanged}");
Console.WriteLine($"是否需要重启 Windows：{session.RestartRequired}");
```

### 2.1 初始化时检查什么

`InitializeAsync` 会串行完成以下工作：

1. 验证当前进程运行在 Windows x64。
2. 获取系统级初始化锁，避免多个进程同时安装驱动。
3. 检查 `com-tool` 服务、Ports 类 Upper Filter 和虚拟总线根设备是否都存在。
4. 如果任一项缺失且 `AutoInstall = true`，将内置安装资源释放到临时目录，以管理员权限运行 `install.ps1`。
5. 安装完成后再次检查驱动套件是否完整。
6. 启动 `com-tool` 服务，并打开监控客户端和虚拟串口客户端。

完整套件已经安装时不会重复安装。安装退出码为 `3010` 时，Session 仍会创建成功，但 `RestartRequired` 为 `true`。此时应尽快重启 Windows，使监控过滤器附加到已经存在的物理串口。

> 测试签名驱动在普通模式下会提示是否启用测试模式。确认后初始化返回 RebootRequired，重启并登录管理员账户后继续安装。完成后请重新初始化 SDK。无人值守程序请关闭自动安装并预先部署驱动。

### 2.2 初始化选项

| 属性 | 默认值 | 说明 |
|---|---:|---|
| `InitializationTimeout` | 30 秒 | 等待系统级初始化锁的最长时间，必须大于 0。 |
| `ServiceStartTimeout` | 15 秒 | 等待 `com-tool` 服务启动的最长时间。 |
| `MonitorReadBufferSize` | 64 KiB | 监控事件读取缓冲区，不能小于事件头。 |
| `VirtualReadBufferSize` | 64 KiB | 虚拟串口数据读取缓冲区，必须能容纳一个最大帧。 |
| `AutoInstall` | `true` | 驱动不完整时是否自动运行安装脚本。 |
| `ForceReinstall` | `false` | 即使检查完整，也强制重装整套驱动。 |

只检查驱动、不允许自动安装：

```csharp
try
{
    // 驱动未安装或安装不完整时直接抛出 NotInstalled
    await using var session = await SerialPortHelperSession.InitializeAsync(
        new SerialPortHelperOptions { AutoInstall = false });
}
catch (SerialPortHelperException ex)
    when (ex.Kind == SerialPortHelperErrorKind.NotInstalled)
{
    Console.Error.WriteLine("串口驱动套件尚未完整安装。");
}
```

## 3. 串口监控

通过 `session.Monitor` 管理监控名单并读取事件。可监控 `COM1` 到 `COM256`，端口名不区分大小写，但必须使用规范格式；例如 `COM3` 有效，`COM03` 无效。

监控名单只保存在当前驱动加载周期内，驱动重载或 Windows 重启后需要重新添加。可以先添加当前不存在的端口，端口以后出现时会自动开始监控。

### 3.1 添加要监控的 COM 口

```csharp
// 将 COM3 加入系统级监控名单
session.Monitor.AddPort("COM3");
```

### 3.2 查询当前监控列表

```csharp
IReadOnlyList<MonitorPortStatus> ports = session.Monitor.QueryPorts();

foreach (var port in ports)
{
    // Present 表示设备当前存在，Monitoring 表示驱动当前正在采集
    Console.WriteLine(
        $"{port.Name}，设备存在：{port.Present}，正在监控：{port.Monitoring}");
}
```

`QueryPorts()` 返回已配置的监控名单，而不只是当前存在的端口：

- `Name`：规范化后的端口名。
- `Present`：该 COM 设备当前是否存在。
- `Monitoring`：过滤器当前是否已经附加并采集数据。

### 3.3 删除正在监控的 COM 口

```csharp
// 从监控名单删除 COM3，调用后不再产生新的 COM3 事件
session.Monitor.RemovePort("COM3");
```

### 3.4 读取一条监控数据

```csharp
using var cancellation = new CancellationTokenSource(TimeSpan.FromSeconds(30));

try
{
    // 没有事件时会异步等待，取消令牌可中止等待
    MonitorEvent item =
        await session.Monitor.ReadEventAsync(cancellation.Token);

    Console.WriteLine($"端口：{item.PortName}");
    Console.WriteLine($"方向：{item.Direction}");
    Console.WriteLine($"数据：{Convert.ToHexString(item.Payload)}");
}
catch (SerialPortHelperException ex)
    when (ex.Kind == SerialPortHelperErrorKind.Cancelled)
{
    Console.WriteLine("等待监控数据已取消。");
}
```

也可以持续读取：

```csharp
using var cancellation = new CancellationTokenSource();

Console.CancelKeyPress += (_, eventArgs) =>
{
    // 阻止 Ctrl+C 立即终止进程，让异步读取先正常退出
    eventArgs.Cancel = true;
    cancellation.Cancel();
};

try
{
    await foreach (var item in
        session.Monitor.ReadEventsAsync(cancellation.Token))
    {
        var direction = item.Direction == MonitorDirection.Transmit
            ? "应用写入串口（TX）"
            : "应用从串口读到数据（RX）";

        Console.WriteLine(
            $"#{item.Sequence} {item.PortName} {direction} " +
            $"{Convert.ToHexString(item.Payload)}");

        if (item.Flags.HasFlag(MonitorEventFlags.Truncated))
        {
            // 单个监控事件最多保留 4096 字节，OriginalSize 是原始长度
            Console.WriteLine($"事件已截断，原始长度：{item.OriginalSize}");
        }

        if (item.Flags.HasFlag(MonitorEventFlags.ReaderOverflow))
        {
            // 读取速度过慢导致环形缓冲区中的旧事件被覆盖
            Console.WriteLine("监控读取发生溢出，事件序列可能不连续。");
        }
    }
}
catch (SerialPortHelperException ex)
    when (ex.Kind == SerialPortHelperErrorKind.Cancelled)
{
    // 用户按下 Ctrl+C，正常结束循环
}
```

`MonitorEvent` 主要字段：

| 字段 | 说明 |
|---|---|
| `Sequence` | 本次驱动加载期间递增的事件序号，可用于发现丢失或乱序。 |
| `TimestampQpc` | 驱动采集事件时的 QPC 时间戳。 |
| `ProcessId` | 发起相关 I/O 的进程 ID。 |
| `Direction` | `Transmit` 表示写入 COM，`Receive` 表示从 COM 读取完成。 |
| `Status` | 底层 I/O 完成状态。 |
| `Flags` | 截断、读取溢出等标志。 |
| `OriginalSize` | 原始 I/O 数据长度；发生截断时可能大于 `Payload.Length`。 |
| `PortName` | 事件所属 COM 口。 |
| `Payload` | 实际捕获的数据字节。 |

## 4. 虚拟串口

通过 `session.VirtualPorts` 创建、查询和删除虚拟串口。虚拟端口列表不会持久化；驱动重载或 Windows 重启后列表为空，需要由应用重新创建。

### 4.1 添加虚拟串口

```csharp
// 自动选择 COM1 到 COM256 中可用的编号
VirtualPortInfo automatic = session.VirtualPorts.CreatePort();

// 也可以明确请求 COM20
VirtualPortInfo requested = session.VirtualPorts.CreatePort(20);

Console.WriteLine($"已创建：{automatic.Name}");
Console.WriteLine($"已创建：{requested.Name}");
```

创建端口时 SDK 负责协调 Windows COM Name Arbiter（`msports.dll` `ComDB`）占号与失败回滚；`PortName`、`FriendlyName`、`\DosDevices\COMn` 和 `SERIALCOMM` 均由 `com_virtual.sys` 驱动在内核直接维护。明确指定的编号必须在 `1..256` 范围内，且不能与已占用端口冲突。

### 4.2 查询已创建的虚拟串口

```csharp
IReadOnlyList<VirtualPortInfo> ports = session.VirtualPorts.QueryPorts();

foreach (var port in ports)
{
    Console.WriteLine(
        $"{port.Name}，状态：{port.State}，已被串口应用打开：{port.IsOpen}，" +
        $"等待串口应用读取：{port.RxQueued} 字节，" +
        $"等待 SDK 读取：{port.TxQueued} 字节");
}
```

`VirtualPortInfo` 字段：

| 字段 | 说明 |
|---|---|
| `Port` / `Name` | 端口编号和 `COMx` 名称。 |
| `State` | `Creating`、`Ready` 或 `Removing` 等生命周期状态。 |
| `IsOpen` | 虚拟 COM 当前是否已被串口应用打开。 |
| `RxQueued` | SDK 已注入、等待串口应用读取的字节数。 |
| `TxQueued` | 串口应用已写入、等待 SDK 数据通道读取的字节数。 |
| `InstanceId` | 本次虚拟设备实例标识。 |

### 4.3 打开虚拟串口数据通道

数据通道在整个系统范围内只能由一个进程、一个通道独占。若其他通道已经打开，会抛出 `DataChannelInUse`。

推荐使用 `OpenMessageChannel()`。它会将同一次 COM 写操作产生的多个驱动帧按 `WriteId` 重新组装为一条完整消息。只有需要处理底层分片时才使用 `OpenFrameChannel()`。

```csharp
// 数据通道应复用，不要为每次读写重复打开
await using VirtualMessageChannel channel =
    session.VirtualPorts.OpenMessageChannel();
```

### 4.4 读取虚拟串口数据

这里的“读取”是指：读取其他串口应用写入虚拟 COM 的数据。

```csharp
using var cancellation = new CancellationTokenSource(TimeSpan.FromSeconds(30));

// 例如另一个程序向 COM20 写入数据后，这里读取完整的一次写入
VirtualMessage message =
    await channel.ReadMessageAsync(cancellation.Token);

Console.WriteLine($"来源：COM{message.Port}");
Console.WriteLine($"WriteId：{message.WriteId}");
Console.WriteLine($"数据：{Convert.ToHexString(message.Payload)}");
```

若需要读取驱动原始帧：

```csharp
await using VirtualFrameChannel frameChannel =
    session.VirtualPorts.OpenFrameChannel();

// 每次返回一个原始分片，可通过 WriteId 和 Flags 自行重组
VirtualFrame frame = await frameChannel.ReadFrameAsync();
Console.WriteLine(
    $"COM{frame.Port}，WriteId={frame.WriteId}，Flags={frame.Flags}");
```

> `VirtualMessageChannel` 和 `VirtualFrameChannel` 都会独占同一个系统级数据通道，不能同时打开。

### 4.5 发送数据给虚拟串口

这里的“发送”是指：把数据注入虚拟 COM 的接收队列，使打开该 COM 的普通串口应用能够读取到这些字节。

```csharp
using System.Text;

byte[] payload = Encoding.UTF8.GetBytes("你好，虚拟串口");

// 将数据注入 COM20，串口应用可从 COM20 读到该数据
await channel.WriteAsync(20, payload);
```

SDK 会自动按驱动允许的最大帧大小分片，并为同一次写入分配统一的 `WriteId`。当每端口接收队列暂时没有空间时，写入会异步等待；可用 `CancellationToken` 取消。

### 4.6 删除虚拟串口

```csharp
// 删除指定虚拟串口 COM20，并释放其 ComDB 占号
session.VirtualPorts.RemovePort(20);

// 不传参数（或传 null）时向驱动发送 port = 0，原子删除全部虚拟串口并释放所有已登记的 ComDB 占号
session.VirtualPorts.RemovePort();
```

生产代码建议在 `finally` 中删除由本进程创建的端口：

```csharp
VirtualPortInfo? created = null;

try
{
    created = session.VirtualPorts.CreatePort();
    Console.WriteLine($"临时端口：{created.Value.Name}");

    // 在这里执行虚拟串口读写
}
finally
{
    if (created is { } port)
    {
        // 无论业务成功还是失败，都尝试清理动态创建的端口
        session.VirtualPorts.RemovePort(port.Port);
    }
}
```

## 5. 完整示例

下面的示例初始化 SDK、自动检查/安装两个驱动、创建虚拟串口、加入监控名单，并同时演示虚拟串口收发。

```csharp
using Laolaolulu.SerialPort;
using System.Text;

try
{
    // 初始化 Session；驱动缺失或不完整时自动弹出 UAC 并运行安装脚本
    await using var session =
        await SerialPortHelperSession.InitializeAsync();

    if (session.RestartRequired)
    {
        Console.WriteLine(
            "驱动已安装，但建议重启 Windows 后再监控已有物理串口。");
    }

    // 自动选择空闲编号并创建虚拟串口
    var created = session.VirtualPorts.CreatePort();
    Console.WriteLine($"已创建 {created.Name}");
    var monitorAdded = false;

    try
    {
        // 将新建端口加入监控名单
        session.Monitor.AddPort(created.Name);
        monitorAdded = true;

        // 查询当前监控名单
        foreach (var item in session.Monitor.QueryPorts())
        {
            Console.WriteLine(
                $"监控项：{item.Name}，存在：{item.Present}，活动：{item.Monitoring}");
        }

        // 打开系统级唯一的消息数据通道
        await using var channel =
            session.VirtualPorts.OpenMessageChannel();

        // 向虚拟 COM 注入数据，普通串口程序可以读到这段内容
        await channel.WriteAsync(
            created.Port,
            Encoding.UTF8.GetBytes("来自 SDK 的数据"));

        using var cancellation = new CancellationTokenSource();
        Console.CancelKeyPress += (_, eventArgs) =>
        {
            // 用 Ctrl+C 结束阻塞读取
            eventArgs.Cancel = true;
            cancellation.Cancel();
        };

        // 读取普通串口程序写入虚拟 COM 的完整消息
        Console.WriteLine(
            $"请使用串口程序向 {created.Name} 写入数据，按 Ctrl+C 退出。");
        var message = await channel.ReadMessageAsync(cancellation.Token);
        Console.WriteLine(
            $"虚拟串口收到：{Convert.ToHexString(message.Payload)}");

        // 读取一条该端口的监控事件
        var monitorEvent =
            await session.Monitor.ReadEventAsync(cancellation.Token);
        Console.WriteLine(
            $"监控事件：{monitorEvent.PortName} {monitorEvent.Direction} " +
            Convert.ToHexString(monitorEvent.Payload));
    }
    finally
    {
        // Session 仍有效时停止监控并删除动态创建的虚拟串口
        try
        {
            if (monitorAdded)
                session.Monitor.RemovePort(created.Name);
        }
        finally
        {
            session.VirtualPorts.RemovePort(created.Port);
        }
    }
}
catch (SerialPortHelperException ex)
{
    Console.Error.WriteLine(
        $"SDK 错误：{ex.Kind}；Win32={ex.NativeErrorCode}；{ex.Message}");
}
```

## 6. 错误处理

SDK 业务错误统一抛出 `SerialPortHelperException`：

```csharp
try
{
    await using var session =
        await SerialPortHelperSession.InitializeAsync();
}
catch (SerialPortHelperException ex)
{
    // Kind 用于程序分支判断，NativeErrorCode 可辅助诊断 Win32 错误
    Console.Error.WriteLine(
        $"错误类型：{ex.Kind}，Win32：{ex.NativeErrorCode}，信息：{ex.Message}");
}
```

常见 `SerialPortHelperErrorKind`：

| 错误 | 常见原因和处理 |
|---|---|
| `UnsupportedPlatform` | 不是 Windows x64 进程。 |
| `NotInstalled` | 驱动不完整且禁用了 `AutoInstall`。 |
| `ElevationCancelled` | 用户取消了 UAC 授权。 |
| `TestSigningRequired` | Windows 未以测试签名模式启动。 |
| `RebootRequired` | 已安排重启以启用测试签名或完成驱动更新，需重启后重新初始化。 |
| `InstallFailed` | 自动安装脚本失败或安装后检查仍不完整。 |
| `ServiceStartFailed` | `com-tool` 服务无法在指定时间内启动。 |
| `DeviceOpenFailed` | 无法打开监控或虚拟串口控制设备。 |
| `InvalidPort` | 端口不在 COM1 到 COM256，或名称格式不规范。 |
| `DataChannelInUse` | 系统中已有进程或通道独占虚拟数据通道。 |
| `Cancelled` | 异步读取或写入被取消。 |
| `Timeout` | 初始化、设备安装收尾或其他等待超时。 |
| `ProtocolError` / `NativeError` | 驱动数据异常或底层 Win32 调用失败。 |

## 7. 并发、资源和数据说明

- 一个 Session 同时持有监控客户端和虚拟串口管理客户端，必须调用 `DisposeAsync`/`Dispose`。
- 监控读取在同一个 `MonitorClient` 内串行化；推荐只运行一个持续读取循环，再由业务层分发事件。
- 虚拟数据通道为系统级单实例；推荐程序启动时打开一次并复用。
- 同一个虚拟数据通道上的写入会串行化，单次大数据写入由 SDK 自动分片。
- COM 监控单事件最多保存 4096 字节；超出时检查 `Truncated` 和 `OriginalSize`。
- 虚拟端口出站环和每端口接收队列容量有限；容量不足时 I/O 等待，不会静默丢弃。
- 监控名单和虚拟端口列表都不跨驱动重载或系统重启持久化。
- `RestartRequired` 主要表示现有物理串口需要在重启后重新枚举，才能确保监控过滤器附加。
