using System.Runtime.InteropServices;

namespace SerialPort.Monitor;

public sealed class MonitorOptions
{
    public TimeSpan InitializationTimeout { get; init; } = TimeSpan.FromSeconds(30);
    public TimeSpan ServiceStartTimeout { get; init; } = TimeSpan.FromSeconds(15);
    public int ReadBufferSize { get; init; } = 64 * 1024;
    public bool AutoInstall { get; init; } = true;
}

public readonly record struct DriverVersion(
    ushort AbiVersion,
    ushort EventHeaderSize,
    uint MaxPayload,
    uint MaxMonitoredPorts);

public readonly record struct PortStatus(string Name, bool Present, bool Monitoring);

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

public enum MonitorErrorKind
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
    ProtocolError,
    NativeError,
}

public sealed class MonitorException : Exception
{
    public MonitorErrorKind Kind { get; }
    public int? NativeErrorCode { get; }

    public MonitorException(
        MonitorErrorKind kind,
        string message,
        int? nativeErrorCode = null,
        Exception? innerException = null)
        : base(message, innerException)
    {
        Kind = kind;
        NativeErrorCode = nativeErrorCode;
    }
}

[StructLayout(LayoutKind.Sequential, Pack = 8)]
internal struct NativeEventHeader
{
    public uint Magic;
    public ushort AbiVersion;
    public ushort HeaderSize;
    public uint RecordSize;
    public uint Flags;
    public ulong Sequence;
    public long TimestampQpc;
    public uint ProcessId;
    public byte Direction;
    public byte Reserved0A;
    public byte Reserved0B;
    public byte Reserved0C;
    public int Status;
    public uint PayloadSize;
    public uint OriginalSize;
    [MarshalAs(UnmanagedType.ByValArray, SizeConst = NativeConstants.PortNameChars)]
    public ushort[] PortName;
    public uint Reserved1;
}
