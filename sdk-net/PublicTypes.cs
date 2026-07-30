// 文件职责：定义 C# SDK 的公共选项、状态、事件、虚拟端口消息和错误类型。

namespace Laolaolulu.SerialPort;

/// <summary>配置 SDK 初始化、服务等待和驱动读取缓冲区。</summary>
// 类型 SerialPortHelperOptions：集中表达该模块的相关数据和操作。
public sealed class SerialPortHelperOptions
{
    /// <summary>等待系统完成并发设备安装的最长时间。</summary>
    // 属性 InitializationTimeout：向调用方公开对应的只读状态或客户端对象。
    public TimeSpan InitializationTimeout { get; init; } = TimeSpan.FromSeconds(30);
    /// <summary>等待驱动服务进入运行状态的最长时间。</summary>
    // 属性 ServiceStartTimeout：向调用方公开对应的只读状态或客户端对象。
    public TimeSpan ServiceStartTimeout { get; init; } = TimeSpan.FromSeconds(15);
    /// <summary>每次从监控设备读取事件时使用的缓冲区字节数。</summary>
    // 属性 MonitorReadBufferSize：向调用方公开对应的只读状态或客户端对象。
    public int MonitorReadBufferSize { get; init; } = 64 * 1024;
    /// <summary>每次从虚拟串口数据通道读取帧时使用的缓冲区字节数。</summary>
    // 属性 VirtualReadBufferSize：向调用方公开对应的只读状态或客户端对象。
    public int VirtualReadBufferSize { get; init; } = 64 * 1024;
    /// <summary>驱动缺失时是否自动启动提权安装程序。</summary>
    // 属性 AutoInstall：向调用方公开对应的只读状态或客户端对象。
    public bool AutoInstall { get; init; } = true;
    /// <summary>是否无条件重新安装完整驱动套件。</summary>
    // 属性 ForceReinstall：向调用方公开对应的只读状态或客户端对象。
    public bool ForceReinstall { get; init; }
}

/// <summary>描述一个监控名单中的串口及其当前设备状态。</summary>
/// <param name="Name">规范化后的 COM 名称。</param>
/// <param name="Present">对应设备当前是否存在。</param>
/// <param name="Monitoring">过滤器当前是否正在采集该端口。</param>
// 类型 MonitorPortStatus：集中表达该模块的相关数据和操作。
public readonly record struct MonitorPortStatus(
    string Name,
    bool Present,
    bool Monitoring);

/// <summary>标识监控事件中的串口数据方向。</summary>
// 类型 MonitorDirection：集中表达该模块的相关数据和操作。
public enum MonitorDirection : byte
{
    /// <summary>应用程序向串口写出的数据。</summary>
    Transmit = 1,
    /// <summary>应用程序从串口读到的数据。</summary>
    Receive = 2,
}

/// <summary>描述监控记录在采集或读取过程中发生的附加情况。</summary>
[Flags]
// 类型 MonitorEventFlags：集中表达该模块的相关数据和操作。
public enum MonitorEventFlags : uint
{
    /// <summary>记录完整且读取器没有丢失更早事件。</summary>
    None = 0,
    /// <summary>原始数据超过单条事件容量，载荷已被截断。</summary>
    Truncated = 1,
    /// <summary>读取器落后于环形队列，部分旧事件已被覆盖。</summary>
    ReaderOverflow = 2,
}

/// <summary>驱动捕获的一条串口收发事件。</summary>
// 类型 MonitorEvent：集中表达该模块的相关数据和操作。
public sealed record MonitorEvent(
    ulong Sequence,
    long TimestampQpc,
    uint ProcessId,
    MonitorDirection Direction,
    int Status,
    MonitorEventFlags Flags,
    uint OriginalSize,
    string PortName,
    byte[] Payload);

/// <summary>虚拟串口槽位的生命周期状态。</summary>
// 类型 VirtualPortState：集中表达该模块的相关数据和操作。
public enum VirtualPortState : byte
{
    /// <summary>槽位尚未分配。</summary>
    Empty = 0,
    /// <summary>PDO 正在创建并等待系统完成枚举。</summary>
    Creating = 1,
    /// <summary>端口已创建并可供应用打开。</summary>
    Ready = 2,
    /// <summary>端口正在移除，不再接受新的数据操作。</summary>
    Removing = 3,
}

/// <summary>描述一个由 com-tool 创建的虚拟串口。</summary>
// 类型 VirtualPortInfo：集中表达该模块的相关数据和操作。
public readonly record struct VirtualPortInfo(
    ushort Port,
    VirtualPortState State,
    bool IsOpen,
    uint RxQueued,
    uint TxQueued,
    ulong InstanceId)
{
    /// <summary>返回用户态使用的规范 COM 名称。</summary>
    // 属性 Name：计算并返回对应的派生值。
    public string Name => $"COM{Port}";
}

/// <summary>标识一个串口写操作在分片帧序列中的位置。</summary>
[Flags]
// 类型 VirtualFrameFlags：集中表达该模块的相关数据和操作。
public enum VirtualFrameFlags : uint
{
    /// <summary>未设置分片边界标志。</summary>
    None = 0,
    /// <summary>当前帧是一次写操作的首帧。</summary>
    Begin = 1,
    /// <summary>当前帧延续同一次写操作。</summary>
    Continue = 2,
    /// <summary>当前帧是一次写操作的末帧。</summary>
    End = 4,
}

/// <summary>虚拟串口数据通道传输的一条原始协议帧。</summary>
// 类型 VirtualFrame：集中表达该模块的相关数据和操作。
public sealed record VirtualFrame(
    ulong Sequence,
    ulong WriteId,
    ushort Port,
    VirtualFrameFlags Flags,
    byte[] Payload);

/// <summary>由一组连续协议帧重组得到的完整串口写消息。</summary>
// 类型 VirtualMessage：集中表达该模块的相关数据和操作。
public sealed record VirtualMessage(
    ulong WriteId,
    ushort Port,
    ulong FirstSequence,
    ulong LastSequence,
    byte[] Payload);

/// <summary>把原生错误和协议错误归类为稳定的 SDK 错误类型。</summary>
// 类型 SerialPortHelperErrorKind：集中表达该模块的相关数据和操作。
public enum SerialPortHelperErrorKind
{
    /// <summary>当前操作系统或进程架构不受支持。</summary>
    UnsupportedPlatform,
    /// <summary>驱动套件尚未完整安装。</summary>
    NotInstalled,
    /// <summary>用户取消了管理员提权。</summary>
    ElevationCancelled,
    /// <summary>安装成功，但必须重启才能继续。</summary>
    RebootRequired,
    /// <summary>系统没有以测试签名模式启动。</summary>
    TestSigningRequired,
    /// <summary>驱动安装程序返回失败。</summary>
    InstallFailed,
    /// <summary>驱动服务未能在期限内启动。</summary>
    ServiceStartFailed,
    /// <summary>无法打开驱动公开的控制设备。</summary>
    DeviceOpenFailed,
    /// <summary>COM 名称或端口号不在允许范围内。</summary>
    InvalidPort,
    /// <summary>虚拟数据通道已被其他句柄独占。</summary>
    DataChannelInUse,
    /// <summary>驱动返回的数据不符合当前 ABI。</summary>
    ProtocolError,
    /// <summary>调用被取消令牌终止。</summary>
    Cancelled,
    /// <summary>操作未在规定时间内完成。</summary>
    Timeout,
    /// <summary>未归入更具体类别的 Win32/NT 原生错误。</summary>
    NativeError,
}

/// <summary>SDK 对外抛出的统一异常，保留稳定类别和可选原生错误码。</summary>
// 类型 SerialPortHelperException：集中表达该模块的相关数据和操作。
public sealed class SerialPortHelperException : Exception
{
    /// <summary>供调用方进行稳定分支处理的错误类别。</summary>
    // 属性 Kind：向调用方公开对应的只读状态或客户端对象。
    public SerialPortHelperErrorKind Kind { get; }
    /// <summary>底层 API 提供的 Win32 或配置管理器错误码。</summary>
    // 属性 NativeErrorCode：向调用方公开对应的只读状态或客户端对象。
    public int? NativeErrorCode { get; }

    /// <summary>创建带分类信息的 SDK 异常。</summary>
    /// <param name="kind">稳定错误类别。</param>
    /// <param name="message">面向开发者的错误说明。</param>
    /// <param name="nativeErrorCode">可选的底层原生错误码。</param>
    /// <param name="innerException">触发当前错误的内部异常。</param>
    // 方法 SerialPortHelperException：封装对应处理步骤，并集中管理其状态与错误边界。
    public SerialPortHelperException(
        SerialPortHelperErrorKind kind,
        string message,
        int? nativeErrorCode = null,
        Exception? innerException = null)
        : base(message, innerException)
    {
        Kind = kind;
        NativeErrorCode = nativeErrorCode;
    }
}
