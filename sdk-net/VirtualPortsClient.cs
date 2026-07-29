using Microsoft.Win32.SafeHandles;
using System.Buffers.Binary;
using System.Runtime.InteropServices;

namespace Laolaolulu.SerialPort;

public sealed class VirtualPortsClient : IDisposable
{
    private const string DevicePath = @"\\.\com-virtual";
    private readonly SafeFileHandle _controlHandle;
    private readonly int _readBufferSize;
    private int _disposed;

    public VirtualDriverVersion Version { get; }

    internal VirtualPortsClient(int readBufferSize)
    {
        _controlHandle = Open(overlapped: false);
        try
        {
            Version = QueryVersion(_controlHandle);
            if (Version.AbiVersion != VirtualNative.AbiVersion ||
                Version.FrameHeaderSize != VirtualNative.FrameHeaderSize ||
                Version.MaxPorts == 0 ||
                Version.MaxPorts > VirtualNative.MaxPorts ||
                Version.MaxFramePayload == 0 ||
                Version.OutboundSlotCount == 0)
                throw new SerialPortHelperException(
                    SerialPortHelperErrorKind.AbiMismatch,
                    $"com-virtual ABI {Version.AbiVersion}/{Version.FrameHeaderSize} is incompatible.");
            var minimum = VirtualNative.Align8(
                checked((int)Version.FrameHeaderSize +
                    (int)Version.MaxFramePayload));
            if (readBufferSize < minimum)
                throw new ArgumentOutOfRangeException(
                    nameof(readBufferSize),
                    $"Virtual read buffer must be at least {minimum} bytes.");
            _readBufferSize = readBufferSize;
        }
        catch
        {
            _controlHandle.Dispose();
            throw;
        }
    }

    public VirtualPortInfo CreatePort(ushort? requestedPort = null)
    {
        ThrowIfDisposed();
        var requested = requestedPort.HasValue
            ? PortValidation.Number(requestedPort.Value)
            : (ushort)0;
        var claim = requested == 0
            ? ClaimResult.AlreadyClaimed
            : ComPortDatabase.Claim(requested);
        var assigned = requested;
        var portCreated = false;
        try
        {
            Span<byte> input = stackalloc byte[4];
            Span<byte> output = stackalloc byte[16];
            BinaryPrimitives.WriteUInt16LittleEndian(input, requested);
            NativeIo.Ioctl(
                _controlHandle, VirtualNative.IoctlAddPort, input, output);
            assigned = BinaryPrimitives.ReadUInt16LittleEndian(output);
            portCreated = true;
            if (requested != 0 && assigned != requested)
                throw Protocol(
                    $"Driver returned COM{assigned} after COM{requested} was requested.");

            if (requested == 0)
                claim = ComPortDatabase.Claim(assigned);
            if (claim == ClaimResult.NewlyClaimed)
                ComPortDatabase.MarkOwned(assigned);
            VirtualPortIdentity.FinalizeInstallation(assigned);

            return new VirtualPortInfo(
                assigned,
                ParseState(output[2]),
                false,
                0,
                0,
                BinaryPrimitives.ReadUInt64LittleEndian(output[8..]));
        }
        catch
        {
            if (portCreated)
            {
                var removeInput = new byte[4];
                BinaryPrimitives.WriteUInt16LittleEndian(
                    removeInput, assigned);
                try
                {
                    NativeIo.Ioctl(
                        _controlHandle,
                        VirtualNative.IoctlRemovePort,
                        removeInput,
                        []);
                }
                catch
                {
                    // Preserve the original creation/claim failure.
                }
            }
            if (claim == ClaimResult.NewlyClaimed)
                ComPortDatabase.RollBackNewClaim(assigned);
            throw;
        }
    }

    public void RemovePort(ushort port)
    {
        ThrowIfDisposed();
        Span<byte> input = stackalloc byte[4];
        BinaryPrimitives.WriteUInt16LittleEndian(
            input, PortValidation.Number(port));
        NativeIo.Ioctl(
            _controlHandle, VirtualNative.IoctlRemovePort, input, []);
        ComPortDatabase.ReleaseIfOwned(port);
    }

    public IReadOnlyList<VirtualPortInfo> QueryPorts()
    {
        ThrowIfDisposed();
        var output = new byte[8 + VirtualNative.MaxPorts * 24];
        NativeIo.Ioctl(
            _controlHandle, VirtualNative.IoctlQueryPorts, [], output);
        var count = BinaryPrimitives.ReadUInt32LittleEndian(output);
        if (count > VirtualNative.MaxPorts)
            throw Protocol("Invalid virtual port count.");
        var result = new List<VirtualPortInfo>((int)count);
        for (var index = 0; index < count; index++)
        {
            var item = output.AsSpan(8 + index * 24, 24);
            result.Add(new VirtualPortInfo(
                BinaryPrimitives.ReadUInt16LittleEndian(item),
                ParseState(item[2]),
                item[3] != 0,
                BinaryPrimitives.ReadUInt32LittleEndian(item[4..]),
                BinaryPrimitives.ReadUInt32LittleEndian(item[8..]),
                BinaryPrimitives.ReadUInt64LittleEndian(item[16..])));
        }
        return result;
    }

    public VirtualFrameChannel OpenFrameChannel()
    {
        ThrowIfDisposed();
        return new VirtualFrameChannel(Version, _readBufferSize);
    }

    public VirtualMessageChannel OpenMessageChannel()
    {
        ThrowIfDisposed();
        return new VirtualMessageChannel(Version, _readBufferSize);
    }

    internal static SafeFileHandle Open(bool overlapped)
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

    private static VirtualDriverVersion QueryVersion(SafeFileHandle handle)
    {
        Span<byte> output = stackalloc byte[20];
        NativeIo.Ioctl(handle, VirtualNative.IoctlGetVersion, [], output);
        return new VirtualDriverVersion(
            BinaryPrimitives.ReadUInt16LittleEndian(output),
            BinaryPrimitives.ReadUInt16LittleEndian(output[2..]),
            BinaryPrimitives.ReadUInt32LittleEndian(output[4..]),
            BinaryPrimitives.ReadUInt32LittleEndian(output[8..]),
            BinaryPrimitives.ReadUInt32LittleEndian(output[12..]),
            BinaryPrimitives.ReadUInt32LittleEndian(output[16..]));
    }

    private static VirtualPortState ParseState(byte value) =>
        Enum.IsDefined((VirtualPortState)value)
            ? (VirtualPortState)value
            : throw Protocol($"Invalid virtual port state {value}.");

    private static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);

    private void ThrowIfDisposed() =>
        ObjectDisposedException.ThrowIf(Volatile.Read(ref _disposed) != 0, this);

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
            _controlHandle.Dispose();
    }
}

public abstract class VirtualDataChannel : IAsyncDisposable, IDisposable
{
    private static long _nextWriteId;
    private readonly SafeFileHandle _handle;
    private readonly FileStream _stream;
    private readonly int _readBufferSize;
    private readonly Queue<VirtualFrame> _pendingFrames = new();
    private readonly SemaphoreSlim _readLock = new(1, 1);
    private readonly SemaphoreSlim _writeLock = new(1, 1);
    private int _disposed;

    protected VirtualDataChannel(
        VirtualDriverVersion version,
        int readBufferSize)
    {
        Version = version;
        _readBufferSize = readBufferSize;
        _handle = VirtualPortsClient.Open(overlapped: true);
        try
        {
            NativeIo.Ioctl(
                _handle,
                VirtualNative.IoctlClaimDataChannel,
                [],
                [],
                overlapped: true);
            _stream = new FileStream(
                _handle,
                FileAccess.ReadWrite,
                readBufferSize,
                isAsync: true);
        }
        catch
        {
            _handle.Dispose();
            throw;
        }
    }

    public VirtualDriverVersion Version { get; }

    public async ValueTask WriteAsync(
        ushort port,
        ReadOnlyMemory<byte> payload,
        CancellationToken cancellationToken = default)
    {
        ThrowIfDisposed();
        PortValidation.Number(port);
        await _writeLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            var writeId = unchecked((ulong)Interlocked.Increment(ref _nextWriteId));
            foreach (var record in VirtualProtocol.BuildInjectionRecords(
                         port,
                         writeId,
                         payload.Span,
                         checked((int)Version.MaxFramePayload)))
            {
                await _stream.WriteAsync(record, cancellationToken)
                    .ConfigureAwait(false);
            }
        }
        catch (OperationCanceledException exception)
        {
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.Cancelled,
                "Virtual port data injection was cancelled.",
                innerException: exception);
        }
        finally
        {
            _writeLock.Release();
        }
    }

    protected async ValueTask<VirtualFrame> ReadNextFrameAsync(
        CancellationToken cancellationToken)
    {
        ThrowIfDisposed();
        await _readLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            if (_pendingFrames.TryDequeue(out var pending))
                return pending;

            var buffer = new byte[_readBufferSize];
            var read = await _stream.ReadAsync(buffer, cancellationToken)
                .ConfigureAwait(false);
            if (read == 0)
                throw Protocol("com-virtual returned an empty frame stream.");
            foreach (var frame in VirtualFrameParser.Parse(
                         buffer.AsSpan(0, read), Version))
                _pendingFrames.Enqueue(frame);
            if (!_pendingFrames.TryDequeue(out var first))
                throw Protocol("No virtual frame was decoded.");
            return first;
        }
        catch (OperationCanceledException exception)
        {
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.Cancelled,
                "Virtual port data reading was cancelled.",
                innerException: exception);
        }
        finally
        {
            _readLock.Release();
        }
    }

    protected static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);

    protected void ThrowIfDisposed() =>
        ObjectDisposedException.ThrowIf(Volatile.Read(ref _disposed) != 0, this);

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            _stream.Dispose();
            _readLock.Dispose();
            _writeLock.Dispose();
        }
    }

    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            await _stream.DisposeAsync().ConfigureAwait(false);
            _readLock.Dispose();
            _writeLock.Dispose();
        }
    }
}

public sealed class VirtualFrameChannel : VirtualDataChannel
{
    internal VirtualFrameChannel(
        VirtualDriverVersion version,
        int readBufferSize)
        : base(version, readBufferSize) { }

    public ValueTask<VirtualFrame> ReadFrameAsync(
        CancellationToken cancellationToken = default) =>
        ReadNextFrameAsync(cancellationToken);
}

public sealed class VirtualMessageChannel : VirtualDataChannel
{
    internal VirtualMessageChannel(
        VirtualDriverVersion version,
        int readBufferSize)
        : base(version, readBufferSize) { }

    public async ValueTask<VirtualMessage> ReadMessageAsync(
        CancellationToken cancellationToken = default)
    {
        var first = await ReadNextFrameAsync(cancellationToken)
            .ConfigureAwait(false);
        if (!first.Flags.HasFlag(VirtualFrameFlags.Begin) ||
            first.Flags.HasFlag(VirtualFrameFlags.Continue))
            throw Protocol("A virtual message did not begin with a BEGIN frame.");

        var frames = new List<VirtualFrame> { first };
        var maximum = checked(
            (long)Version.MaxFramePayload * Version.OutboundSlotCount);
        long payloadSize = first.Payload.Length;
        var last = first;
        while (!last.Flags.HasFlag(VirtualFrameFlags.End))
        {
            if ((uint)frames.Count >= Version.OutboundSlotCount)
                throw Protocol("Virtual message exceeds the driver frame capacity.");
            var next = await ReadNextFrameAsync(cancellationToken)
                .ConfigureAwait(false);
            if (next.Port != first.Port ||
                next.WriteId != first.WriteId ||
                next.Sequence != last.Sequence + 1 ||
                next.Flags.HasFlag(VirtualFrameFlags.Begin) ||
                !next.Flags.HasFlag(VirtualFrameFlags.Continue))
                throw Protocol("Virtual message frame sequence is inconsistent.");
            payloadSize += next.Payload.Length;
            if (payloadSize > maximum)
                throw Protocol("Virtual message exceeds the driver byte capacity.");
            frames.Add(next);
            last = next;
        }
        return VirtualProtocol.Reassemble(frames, Version);
    }
}

internal static class VirtualFrameParser
{
    internal static List<VirtualFrame> Parse(
        ReadOnlySpan<byte> input,
        VirtualDriverVersion version)
    {
        var result = new List<VirtualFrame>();
        var offset = 0;
        while (offset < input.Length)
        {
            var remaining = input[offset..];
            if (remaining.Length < VirtualNative.FrameHeaderSize)
                throw Protocol("Short virtual frame header.");
            var magic = BinaryPrimitives.ReadUInt32LittleEndian(remaining);
            var abi = BinaryPrimitives.ReadUInt16LittleEndian(remaining[4..]);
            var headerSize = BinaryPrimitives.ReadUInt16LittleEndian(remaining[6..]);
            var recordSize =
                checked((int)BinaryPrimitives.ReadUInt32LittleEndian(remaining[8..]));
            var flags =
                (VirtualFrameFlags)BinaryPrimitives.ReadUInt32LittleEndian(remaining[12..]);
            var payloadSize =
                checked((int)BinaryPrimitives.ReadUInt32LittleEndian(remaining[36..]));
            if (magic != VirtualNative.FrameMagic ||
                abi != VirtualNative.AbiVersion ||
                headerSize != VirtualNative.FrameHeaderSize ||
                recordSize != VirtualNative.Align8(headerSize + payloadSize) ||
                recordSize > remaining.Length ||
                payloadSize > version.MaxFramePayload ||
                remaining[34] != 1 ||
                (flags & ~(VirtualFrameFlags.Begin |
                    VirtualFrameFlags.Continue |
                    VirtualFrameFlags.End)) != 0)
                throw Protocol($"Invalid virtual frame at offset {offset}.");
            var port = BinaryPrimitives.ReadUInt16LittleEndian(remaining[32..]);
            PortValidation.Number(port);
            result.Add(new VirtualFrame(
                BinaryPrimitives.ReadUInt64LittleEndian(remaining[16..]),
                BinaryPrimitives.ReadUInt64LittleEndian(remaining[24..]),
                port,
                flags,
                remaining.Slice(headerSize, payloadSize).ToArray()));
            offset += recordSize;
        }
        return result;
    }

    private static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);
}

internal static class VirtualProtocol
{
    internal static List<byte[]> BuildInjectionRecords(
        ushort port,
        ulong writeId,
        ReadOnlySpan<byte> payload,
        int maximum)
    {
        PortValidation.Number(port);
        if (maximum <= 0)
            throw new ArgumentOutOfRangeException(nameof(maximum));
        var frameCount = payload.Length == 0
            ? 1
            : (payload.Length + maximum - 1) / maximum;
        var records = new List<byte[]>(frameCount);
        var offset = 0;
        for (var index = 0; index < frameCount; index++)
        {
            var size = Math.Min(maximum, payload.Length - offset);
            var flags = index == 0
                ? VirtualFrameFlags.Begin
                : VirtualFrameFlags.Continue;
            if (index + 1 == frameCount)
                flags |= VirtualFrameFlags.End;
            var recordSize =
                VirtualNative.Align8(VirtualNative.FrameHeaderSize + size);
            var record = new byte[recordSize];
            BinaryPrimitives.WriteUInt32LittleEndian(
                record, VirtualNative.FrameMagic);
            BinaryPrimitives.WriteUInt16LittleEndian(
                record.AsSpan(4), VirtualNative.AbiVersion);
            BinaryPrimitives.WriteUInt16LittleEndian(
                record.AsSpan(6), VirtualNative.FrameHeaderSize);
            BinaryPrimitives.WriteUInt32LittleEndian(
                record.AsSpan(8), (uint)recordSize);
            BinaryPrimitives.WriteUInt32LittleEndian(
                record.AsSpan(12), (uint)flags);
            BinaryPrimitives.WriteUInt64LittleEndian(
                record.AsSpan(24), writeId);
            BinaryPrimitives.WriteUInt16LittleEndian(
                record.AsSpan(32), port);
            record[34] = 2;
            BinaryPrimitives.WriteUInt32LittleEndian(
                record.AsSpan(36), (uint)size);
            payload.Slice(offset, size)
                .CopyTo(record.AsSpan(VirtualNative.FrameHeaderSize));
            records.Add(record);
            offset += size;
        }
        return records;
    }

    internal static VirtualMessage Reassemble(
        IReadOnlyList<VirtualFrame> frames,
        VirtualDriverVersion version)
    {
        if (frames.Count == 0)
            throw Protocol("Virtual message has no frames.");
        var first = frames[0];
        if (!first.Flags.HasFlag(VirtualFrameFlags.Begin) ||
            first.Flags.HasFlag(VirtualFrameFlags.Continue))
            throw Protocol("A virtual message did not begin with a BEGIN frame.");
        var maximum = checked(
            (long)version.MaxFramePayload * version.OutboundSlotCount);
        using var payload = new MemoryStream();
        payload.Write(first.Payload);
        var previous = first;
        for (var index = 1; index < frames.Count; index++)
        {
            var frame = frames[index];
            if (frame.Port != first.Port ||
                frame.WriteId != first.WriteId ||
                frame.Sequence != previous.Sequence + 1 ||
                frame.Flags.HasFlag(VirtualFrameFlags.Begin) ||
                !frame.Flags.HasFlag(VirtualFrameFlags.Continue))
                throw Protocol("Virtual message frame sequence is inconsistent.");
            if (payload.Length + frame.Payload.Length > maximum)
                throw Protocol("Virtual message exceeds the driver capacity.");
            payload.Write(frame.Payload);
            previous = frame;
        }
        if (!previous.Flags.HasFlag(VirtualFrameFlags.End))
            throw Protocol("A virtual message did not end with an END frame.");
        return new VirtualMessage(
            first.WriteId,
            first.Port,
            first.Sequence,
            previous.Sequence,
            payload.ToArray());
    }

    private static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);
}
