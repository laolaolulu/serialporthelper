namespace Laolaolulu.SerialPort;

public sealed class SerialPortHelperOptions
{
    public TimeSpan InitializationTimeout { get; init; } = TimeSpan.FromSeconds(30);
    public TimeSpan ServiceStartTimeout { get; init; } = TimeSpan.FromSeconds(15);
    public int MonitorReadBufferSize { get; init; } = 64 * 1024;
    public int VirtualReadBufferSize { get; init; } = 64 * 1024;
    public bool AutoInstall { get; init; } = true;
    public bool ForceReinstall { get; init; }
}

public readonly record struct MonitorDriverVersion(
    ushort AbiVersion,
    ushort EventHeaderSize,
    uint MaxPayload,
    uint MaxMonitoredPorts);

public readonly record struct VirtualDriverVersion(
    ushort AbiVersion,
    ushort FrameHeaderSize,
    uint MaxPorts,
    uint MaxFramePayload,
    uint OutboundSlotCount,
    uint PortRxCapacity);

public readonly record struct MonitorPortStatus(
    string Name,
    bool Present,
    bool Monitoring);

public enum MonitorDirection : byte
{
    Transmit = 1,
    Receive = 2,
}

[Flags]
public enum MonitorEventFlags : uint
{
    None = 0,
    Truncated = 1,
    ReaderOverflow = 2,
}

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

public enum VirtualPortState : byte
{
    Empty = 0,
    Creating = 1,
    Ready = 2,
    Removing = 3,
}

public readonly record struct VirtualPortInfo(
    ushort Port,
    VirtualPortState State,
    bool IsOpen,
    uint RxQueued,
    uint TxQueued,
    ulong InstanceId)
{
    public string Name => $"COM{Port}";
}

[Flags]
public enum VirtualFrameFlags : uint
{
    None = 0,
    Begin = 1,
    Continue = 2,
    End = 4,
}

public sealed record VirtualFrame(
    ulong Sequence,
    ulong WriteId,
    ushort Port,
    VirtualFrameFlags Flags,
    byte[] Payload);

public sealed record VirtualMessage(
    ulong WriteId,
    ushort Port,
    ulong FirstSequence,
    ulong LastSequence,
    byte[] Payload);

public enum SerialPortHelperErrorKind
{
    UnsupportedPlatform,
    NotInstalled,
    ElevationCancelled,
    RebootRequired,
    TestSigningRequired,
    InstallFailed,
    ServiceStartFailed,
    DeviceOpenFailed,
    AbiMismatch,
    InvalidPort,
    DataChannelInUse,
    ProtocolError,
    Cancelled,
    Timeout,
    NativeError,
}

public sealed class SerialPortHelperException : Exception
{
    public SerialPortHelperErrorKind Kind { get; }
    public int? NativeErrorCode { get; }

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
