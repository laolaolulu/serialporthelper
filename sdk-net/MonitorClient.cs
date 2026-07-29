using Microsoft.Win32.SafeHandles;
using System.Buffers.Binary;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;

namespace Laolaolulu.SerialPort;

public sealed class MonitorClient : IAsyncDisposable, IDisposable
{
    private const string DevicePath = @"\\.\com-monitor";
    private readonly SafeFileHandle _controlHandle;
    private readonly FileStream _stream;
    private readonly int _readBufferSize;
    private readonly Queue<MonitorEvent> _pendingEvents = new();
    private readonly SemaphoreSlim _readLock = new(1, 1);
    private int _disposed;

    public MonitorDriverVersion Version { get; }

    internal MonitorClient(int readBufferSize)
    {
        if (readBufferSize < MonitorNative.EventHeaderSize)
            throw new ArgumentOutOfRangeException(nameof(readBufferSize));
        _readBufferSize = readBufferSize;
        _controlHandle = Open(overlapped: false);
        try
        {
            Version = QueryVersion(_controlHandle);
            if (Version.AbiVersion != MonitorNative.AbiVersion ||
                Version.EventHeaderSize != MonitorNative.EventHeaderSize)
                throw new SerialPortHelperException(
                    SerialPortHelperErrorKind.AbiMismatch,
                    $"com-monitor ABI {Version.AbiVersion}/{Version.EventHeaderSize} is incompatible.");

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

    public void AddPort(string portName) => ChangePort(portName, true);

    public void RemovePort(string portName) => ChangePort(portName, false);

    public IReadOnlyList<MonitorPortStatus> QueryPorts()
    {
        ThrowIfDisposed();
        var output = new byte[8 + MonitorNative.MaxPorts * 68];
        NativeIo.Ioctl(_controlHandle, MonitorNative.IoctlQueryPorts, [], output);
        var count = BinaryPrimitives.ReadUInt32LittleEndian(output);
        if (count > MonitorNative.MaxPorts)
            throw Protocol("Invalid monitor port count.");

        var result = new List<MonitorPortStatus>((int)count);
        for (var index = 0; index < count; index++)
        {
            var entry = output.AsSpan(8 + index * 68, 68);
            result.Add(new MonitorPortStatus(
                EventParser.ReadUtf16(entry[..64]).ToUpperInvariant(),
                entry[64] != 0,
                entry[65] != 0));
        }
        return result;
    }

    public async ValueTask<MonitorEvent> ReadEventAsync(
        CancellationToken cancellationToken = default)
    {
        ThrowIfDisposed();
        await _readLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            if (_pendingEvents.TryDequeue(out var pending))
                return pending;

            var buffer = new byte[_readBufferSize];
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

    public MonitorEvent ReadEvent(CancellationToken cancellationToken = default) =>
        ReadEventAsync(cancellationToken).AsTask().GetAwaiter().GetResult();

    public async IAsyncEnumerable<MonitorEvent> ReadEventsAsync(
        [EnumeratorCancellation] CancellationToken cancellationToken = default)
    {
        while (true)
            yield return await ReadEventAsync(cancellationToken).ConfigureAwait(false);
    }

    private void ChangePort(string name, bool add)
    {
        ThrowIfDisposed();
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

    private static MonitorDriverVersion QueryVersion(SafeFileHandle handle)
    {
        Span<byte> output = stackalloc byte[12];
        NativeIo.Ioctl(handle, MonitorNative.IoctlGetVersion, [], output);
        return new MonitorDriverVersion(
            BinaryPrimitives.ReadUInt16LittleEndian(output),
            BinaryPrimitives.ReadUInt16LittleEndian(output[2..]),
            BinaryPrimitives.ReadUInt32LittleEndian(output[4..]),
            BinaryPrimitives.ReadUInt32LittleEndian(output[8..]));
    }

    private static SafeFileHandle Open(bool overlapped)
    {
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
        var error = Marshal.GetLastWin32Error();
        handle.Dispose();
        throw new SerialPortHelperException(
            SerialPortHelperErrorKind.DeviceOpenFailed,
            $"Could not open {DevicePath}.",
            error);
    }

    private static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);

    private void ThrowIfDisposed() =>
        ObjectDisposedException.ThrowIf(Volatile.Read(ref _disposed) != 0, this);

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            _stream.Dispose();
            _controlHandle.Dispose();
            _readLock.Dispose();
        }
    }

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

internal static class PortValidation
{
    internal static string Normalize(string name)
    {
        ArgumentNullException.ThrowIfNull(name);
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

    internal static ushort Number(ushort port)
    {
        if (port is < 1 or > 256)
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.InvalidPort,
                "Port number must be 1 through 256.");
        return port;
    }
}
