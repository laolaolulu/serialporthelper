// 文件职责：提供监控端口配置、状态查询以及同步和异步事件读取客户端。

using Microsoft.Win32.SafeHandles;
using System.Buffers.Binary;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text;

namespace Laolaolulu.SerialPort;

// 类型 MonitorClient：集中表达该模块的相关数据和操作。
public sealed class MonitorClient : IAsyncDisposable, IDisposable
{
    // 字段 DevicePath：保存名称、路径或文本配置值。
    private const string DevicePath = @"\\.\com-monitor";
    // 字段 _controlHandle：保存对应的系统资源或同步对象句柄。
    private readonly SafeFileHandle _controlHandle;
    // 字段 _stream：保存当前处理步骤所需的中间值。
    private readonly FileStream _stream;
    // 字段 _readBufferSize：保存长度、数量或容量限制。
    private readonly int _readBufferSize;
    // 字段 _pendingEvents：保存当前处理步骤所需的中间值。
    private readonly Queue<MonitorEvent> _pendingEvents = new();
    // 字段 _readLock：保存对应的系统资源或同步对象句柄。
    private readonly SemaphoreSlim _readLock = new(1, 1);
    // 字段 _disposed：记录对应条件或生命周期状态。
    private int _disposed;

    // 方法 MonitorClient：封装对应处理步骤，并集中管理其状态与错误边界。
    internal MonitorClient(int readBufferSize)
    {
        if (readBufferSize < MonitorNative.EventHeaderSize)
            throw new ArgumentOutOfRangeException(nameof(readBufferSize));
        _readBufferSize = readBufferSize;
        _controlHandle = Open(overlapped: false);
        try
        {
            // 局部变量 readHandle：保存对应的系统资源或同步对象句柄。
            var readHandle = Open(overlapped: true);
            _stream = new FileStream(
                readHandle, FileAccess.ReadWrite, readBufferSize, isAsync: true);
        }
        catch
        {
            _controlHandle.Dispose();
            throw;
        }
    }

    // 方法 AddPort：添加并登记指定对象。
    public void AddPort(string portName) => ChangePort(portName, true);

    // 方法 RemovePort：移除指定对象并清理关联状态。
    public void RemovePort(string portName) => ChangePort(portName, false);

    // 方法 QueryPorts：查询并返回对应状态或标识值。
    public IReadOnlyList<MonitorPortStatus> QueryPorts()
    {
        ThrowIfDisposed();
        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        var output = new byte[8 + MonitorNative.MaxPorts * 68];
        NativeIo.Ioctl(_controlHandle, MonitorNative.IoctlQueryPorts, [], output);
        // 局部变量 count：保存长度、数量或容量限制。
        var count = BinaryPrimitives.ReadUInt32LittleEndian(output);
        if (count > MonitorNative.MaxPorts)
            throw Protocol("Invalid monitor port count.");

        // 局部变量 result：保存操作返回的状态码或结果。
        var result = new List<MonitorPortStatus>((int)count);
        for (var index = 0; index < count; index++)
        {
            // 局部变量 entry：保存当前处理步骤所需的中间值。
            var entry = output.AsSpan(8 + index * 68, 68);
            result.Add(new MonitorPortStatus(
                EventParser.ReadUtf16(entry[..64]).ToUpperInvariant(),
                entry[64] != 0,
                entry[65] != 0));
        }
        return result;
    }

    // 方法 ReadEventAsync：读取并解析输入数据，返回校验后的结果。
    public async ValueTask<MonitorEvent> ReadEventAsync(
        CancellationToken cancellationToken = default)
    {
        ThrowIfDisposed();
        await _readLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            if (_pendingEvents.TryDequeue(out var pending))
                return pending;

            // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
            var buffer = new byte[_readBufferSize];
            // 局部变量 read：保存当前处理步骤所需的中间值。
            var read = await _stream.ReadAsync(buffer, cancellationToken)
                .ConfigureAwait(false);
            if (read == 0)
                throw Protocol("com-monitor returned an empty event stream.");
            foreach (var item in EventParser.Parse(buffer.AsSpan(0, read)))
                _pendingEvents.Enqueue(item);
            if (!_pendingEvents.TryDequeue(out var first))
                throw Protocol("No monitor event was decoded.");
            return first;
        }
        catch (OperationCanceledException exception)
        {
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.Cancelled,
                "Monitor event reading was cancelled.",
                innerException: exception);
        }
        finally
        {
            _readLock.Release();
        }
    }

    // 方法 ReadEvent：读取并解析输入数据，返回校验后的结果。
    public MonitorEvent ReadEvent(CancellationToken cancellationToken = default) =>
        ReadEventAsync(cancellationToken).AsTask().GetAwaiter().GetResult();

    // 方法 ReadEventsAsync：读取并解析输入数据，返回校验后的结果。
    public async IAsyncEnumerable<MonitorEvent> ReadEventsAsync(
        [EnumeratorCancellation] CancellationToken cancellationToken = default)
    {
        while (true)
            yield return await ReadEventAsync(cancellationToken).ConfigureAwait(false);
    }

    // 方法 ChangePort：更新对应配置或运行状态。
    private void ChangePort(string name, bool add)
    {
        ThrowIfDisposed();
        // 局部变量 normalized：保存当前处理步骤所需的中间值。
        var normalized = PortValidation.Normalize(name);
        Span<byte> input = stackalloc byte[MonitorNative.PortNameChars * 2];
        for (var index = 0; index < normalized.Length; index++)
            BinaryPrimitives.WriteUInt16LittleEndian(
                input[(index * 2)..], normalized[index]);
        NativeIo.Ioctl(
            _controlHandle,
            add ? MonitorNative.IoctlAddPort : MonitorNative.IoctlRemovePort,
            input,
            []);
    }

    // 方法 Open：打开对应设备或系统资源并返回受管句柄。
    private static SafeFileHandle Open(bool overlapped)
    {
        // 局部变量 handle：保存对应的系统资源或同步对象句柄。
        var handle = NativeMethods.CreateFile(
            DevicePath,
            NativeConstants.GenericRead | NativeConstants.GenericWrite,
            NativeConstants.FileShareRead | NativeConstants.FileShareWrite,
            0,
            NativeConstants.OpenExisting,
            overlapped ? NativeConstants.FileFlagOverlapped : 0,
            0);
        if (!handle.IsInvalid)
            return handle;
        // 局部变量 error：保存操作返回的状态码或结果。
        var error = Marshal.GetLastWin32Error();
        handle.Dispose();
        throw new SerialPortHelperException(
            SerialPortHelperErrorKind.DeviceOpenFailed,
            $"Could not open {DevicePath}.",
            error);
    }

    // 方法 Protocol：封装对应处理步骤，并集中管理其状态与错误边界。
    private static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);

    // 方法 ThrowIfDisposed：封装对应处理步骤，并集中管理其状态与错误边界。
    private void ThrowIfDisposed() =>
        ObjectDisposedException.ThrowIf(Volatile.Read(ref _disposed) != 0, this);

    // 方法 Dispose：释放持有的句柄、内存或同步资源。
    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            _stream.Dispose();
            _controlHandle.Dispose();
            _readLock.Dispose();
        }
    }

    // 方法 DisposeAsync：释放持有的句柄、内存或同步资源。
    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            await _stream.DisposeAsync().ConfigureAwait(false);
            _controlHandle.Dispose();
            _readLock.Dispose();
        }
    }
}

// 类型 PortValidation：集中表达该模块的相关数据和操作。
internal static class PortValidation
{
    // 方法 Normalize：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static string Normalize(string name)
    {
        ArgumentNullException.ThrowIfNull(name);
        // 局部变量 value：保存名称、路径或文本配置值。
        var value = name.ToUpperInvariant();
        if (!value.StartsWith("COM", StringComparison.Ordinal) ||
            !ushort.TryParse(value.AsSpan(3), out var port) ||
            port is < 1 or > 256 ||
            value != $"COM{port}")
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.InvalidPort,
                "Port must be COM1 through COM256.");
        return value;
    }

    // 方法 Number：查询并返回对应状态或标识值。
    internal static ushort Number(ushort port)
    {
        if (port is < 1 or > 256)
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.InvalidPort,
                "Port number must be 1 through 256.");
        return port;
    }
}


// 类型 EventParser：集中表达该模块的相关数据和操作。
internal static class EventParser
{
    // 方法 Parse：读取并解析输入数据，返回校验后的结果。
    internal static List<MonitorEvent> Parse(ReadOnlySpan<byte> input)
    {
        // 局部变量 events：保存当前处理步骤所需的中间值。
        var events = new List<MonitorEvent>();
        // 局部变量 offset：保存当前对象的编号、位置或唯一标识。
        var offset = 0;
        while (offset < input.Length)
        {
            // 局部变量 remaining：保存当前处理步骤所需的中间值。
            var remaining = input[offset..];
            if (remaining.Length < MonitorNative.EventHeaderSize)
                throw Protocol("Short monitor event header.");

            // 局部变量 magic：保存当前处理步骤所需的中间值。
            var magic = BinaryPrimitives.ReadUInt32LittleEndian(remaining);
            // 局部变量 recordSize：保存长度、数量或容量限制。
            var recordSize = BinaryPrimitives.ReadUInt32LittleEndian(remaining[4..]);
            // 局部变量 payloadSize：保存长度、数量或容量限制。
            var payloadSize = BinaryPrimitives.ReadUInt32LittleEndian(remaining[36..]);
            if (magic != MonitorNative.EventMagic ||
                recordSize < MonitorNative.EventHeaderSize ||
                recordSize > remaining.Length ||
                payloadSize > recordSize - MonitorNative.EventHeaderSize)
                throw Protocol($"Invalid monitor event at offset {offset}.");

            // 局部变量 direction：保存当前处理步骤所需的中间值。
            var direction = remaining[44] switch
            {
                1 => MonitorDirection.Transmit,
                2 => MonitorDirection.Receive,
                _ => throw Protocol($"Invalid monitor direction at offset {offset}."),
            };
            events.Add(new MonitorEvent(
                BinaryPrimitives.ReadUInt64LittleEndian(remaining[16..]),
                BinaryPrimitives.ReadInt64LittleEndian(remaining[24..]),
                BinaryPrimitives.ReadUInt32LittleEndian(remaining[12..]),
                direction,
                BinaryPrimitives.ReadInt32LittleEndian(remaining[32..]),
                (MonitorEventFlags)BinaryPrimitives.ReadUInt32LittleEndian(remaining[8..]),
                BinaryPrimitives.ReadUInt32LittleEndian(remaining[40..]),
                ReadUtf16(remaining.Slice(48, MonitorNative.PortNameChars * 2)),
                remaining.Slice(MonitorNative.EventHeaderSize, checked((int)payloadSize)).ToArray()));
            offset += checked((int)recordSize);
        }
        return events;
    }

    // 方法 ReadUtf16：读取并解析输入数据，返回校验后的结果。
    internal static string ReadUtf16(ReadOnlySpan<byte> bytes)
    {
        // 局部变量 length：保存长度、数量或容量限制。
        var length = 0;
        while (length < bytes.Length / 2 &&
               BinaryPrimitives.ReadUInt16LittleEndian(bytes[(length * 2)..]) != 0)
            length++;
        return Encoding.Unicode.GetString(bytes[..(length * 2)]);
    }

    // 方法 Protocol：封装对应处理步骤，并集中管理其状态与错误边界。
    private static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);
}
