// 文件职责：提供虚拟端口管理、帧收发、消息分片和重组的托管客户端。

using Microsoft.Win32.SafeHandles;
using System.Buffers.Binary;
using System.Runtime.InteropServices;
using Microsoft.Win32;

namespace Laolaolulu.SerialPort;

// 类型 VirtualPortsClient：集中表达该模块的相关数据和操作。
public sealed class VirtualPortsClient : IDisposable
{
    // 字段 DevicePath：保存名称、路径或文本配置值。
    private const string DevicePath = @"\\.\com-virtual";
    // 字段 _controlHandle：保存对应的系统资源或同步对象句柄。
    private readonly SafeFileHandle _controlHandle;
    // 字段 _readBufferSize：保存长度、数量或容量限制。
    private readonly int _readBufferSize;
    // 字段 _disposed：记录对应条件或生命周期状态。
    private int _disposed;

    // 方法 VirtualPortsClient：封装对应处理步骤，并集中管理其状态与错误边界。
    internal VirtualPortsClient(int readBufferSize)
    {
        _controlHandle = Open(overlapped: false);
        try
        {
            // 局部变量 minimum：保存长度、数量或容量限制。
            var minimum = VirtualNative.Align8(
                VirtualNative.FrameHeaderSize + VirtualNative.MaxFramePayload);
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

    // 方法 CreatePort：创建并配置对应对象或设备资源。
    public VirtualPortInfo CreatePort(ushort? requestedPort = null)
    {
        ThrowIfDisposed();
        // 局部变量 requested：保存当前处理步骤所需的中间值。
        var requested = requestedPort.HasValue
            ? PortValidation.Number(requestedPort.Value)
            : (ushort)0;
        // 局部变量 claim：保存当前处理步骤所需的中间值。
        var claim = requested == 0
            ? ClaimResult.AlreadyClaimed
            : ComPortDatabase.Claim(requested);
        // 局部变量 assigned：保存当前处理步骤所需的中间值。
        var assigned = requested;
        // 局部变量 portCreated：保存当前处理步骤所需的中间值。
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
                // 局部变量 removeInput：保存当前处理的二进制数据或缓冲区。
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

    // 方法 RemovePort：移除指定对象并清理关联状态。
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

    // 方法 QueryPorts：查询并返回对应状态或标识值。
    public IReadOnlyList<VirtualPortInfo> QueryPorts()
    {
        ThrowIfDisposed();
        // 局部变量 output：保存当前处理的二进制数据或缓冲区。
        var output = new byte[8 + VirtualNative.MaxPorts * 24];
        NativeIo.Ioctl(
            _controlHandle, VirtualNative.IoctlQueryPorts, [], output);
        // 局部变量 count：保存长度、数量或容量限制。
        var count = BinaryPrimitives.ReadUInt32LittleEndian(output);
        if (count > VirtualNative.MaxPorts)
            throw Protocol("Invalid virtual port count.");
        // 局部变量 result：保存操作返回的状态码或结果。
        var result = new List<VirtualPortInfo>((int)count);
        for (var index = 0; index < count; index++)
        {
            // 局部变量 item：保存当前处理步骤所需的中间值。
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

    // 方法 OpenFrameChannel：打开对应设备或系统资源并返回受管句柄。
    public VirtualFrameChannel OpenFrameChannel()
    {
        ThrowIfDisposed();
        return new VirtualFrameChannel(_readBufferSize);
    }

    // 方法 OpenMessageChannel：打开对应设备或系统资源并返回受管句柄。
    public VirtualMessageChannel OpenMessageChannel()
    {
        ThrowIfDisposed();
        return new VirtualMessageChannel(_readBufferSize);
    }

    // 方法 Open：打开对应设备或系统资源并返回受管句柄。
    internal static SafeFileHandle Open(bool overlapped)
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

    // 方法 ParseState：读取并解析输入数据，返回校验后的结果。
    private static VirtualPortState ParseState(byte value) =>
        Enum.IsDefined((VirtualPortState)value)
            ? (VirtualPortState)value
            : throw Protocol($"Invalid virtual port state {value}.");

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
            _controlHandle.Dispose();
    }
}

public abstract class VirtualDataChannel : IAsyncDisposable, IDisposable
{
    // 字段 _nextWriteId：保存当前对象的编号、位置或唯一标识。
    private static long _nextWriteId;
    // 字段 _handle：保存对应的系统资源或同步对象句柄。
    private readonly SafeFileHandle _handle;
    // 字段 _stream：保存当前处理步骤所需的中间值。
    private readonly FileStream _stream;
    // 字段 _readBufferSize：保存长度、数量或容量限制。
    private readonly int _readBufferSize;
    // 字段 _pendingFrames：保存当前处理步骤所需的中间值。
    private readonly Queue<VirtualFrame> _pendingFrames = new();
    // 字段 _readLock：保存对应的系统资源或同步对象句柄。
    private readonly SemaphoreSlim _readLock = new(1, 1);
    // 字段 _writeLock：保存对应的系统资源或同步对象句柄。
    private readonly SemaphoreSlim _writeLock = new(1, 1);
    // 字段 _disposed：记录对应条件或生命周期状态。
    private int _disposed;

    // 方法 VirtualDataChannel：封装对应处理步骤，并集中管理其状态与错误边界。
    protected VirtualDataChannel(int readBufferSize)
    {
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

    // 方法 WriteAsync：编码或写入目标数据结构。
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
            // 局部变量 writeId：保存当前对象的编号、位置或唯一标识。
            var writeId = unchecked((ulong)Interlocked.Increment(ref _nextWriteId));
            foreach (var record in VirtualProtocol.BuildInjectionRecords(
                         port,
                         writeId,
                         payload.Span,
                         VirtualNative.MaxFramePayload))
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

    // 方法 ReadNextFrameAsync：读取并解析输入数据，返回校验后的结果。
    protected async ValueTask<VirtualFrame> ReadNextFrameAsync(
        CancellationToken cancellationToken)
    {
        ThrowIfDisposed();
        await _readLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            if (_pendingFrames.TryDequeue(out var pending))
                return pending;

            // 局部变量 buffer：保存当前处理的二进制数据或缓冲区。
            var buffer = new byte[_readBufferSize];
            // 局部变量 read：保存当前处理步骤所需的中间值。
            var read = await _stream.ReadAsync(buffer, cancellationToken)
                .ConfigureAwait(false);
            if (read == 0)
                throw Protocol("com-virtual returned an empty frame stream.");
            foreach (var frame in VirtualFrameParser.Parse(buffer.AsSpan(0, read)))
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

    // 方法 Protocol：封装对应处理步骤，并集中管理其状态与错误边界。
    protected static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);

    // 方法 ThrowIfDisposed：封装对应处理步骤，并集中管理其状态与错误边界。
    protected void ThrowIfDisposed() =>
        ObjectDisposedException.ThrowIf(Volatile.Read(ref _disposed) != 0, this);

    // 方法 Dispose：释放持有的句柄、内存或同步资源。
    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            _stream.Dispose();
            _readLock.Dispose();
            _writeLock.Dispose();
        }
    }

    // 方法 DisposeAsync：释放持有的句柄、内存或同步资源。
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

// 类型 VirtualFrameChannel：集中表达该模块的相关数据和操作。
public sealed class VirtualFrameChannel : VirtualDataChannel
{
    // 方法 VirtualFrameChannel：封装对应处理步骤，并集中管理其状态与错误边界。
    internal VirtualFrameChannel(int readBufferSize) : base(readBufferSize) { }

    // 方法 ReadFrameAsync：读取并解析输入数据，返回校验后的结果。
    public ValueTask<VirtualFrame> ReadFrameAsync(
        CancellationToken cancellationToken = default) =>
        ReadNextFrameAsync(cancellationToken);
}

// 类型 VirtualMessageChannel：集中表达该模块的相关数据和操作。
public sealed class VirtualMessageChannel : VirtualDataChannel
{
    // 方法 VirtualMessageChannel：封装对应处理步骤，并集中管理其状态与错误边界。
    internal VirtualMessageChannel(int readBufferSize) : base(readBufferSize) { }

    // 方法 ReadMessageAsync：读取并解析输入数据，返回校验后的结果。
    public async ValueTask<VirtualMessage> ReadMessageAsync(
        CancellationToken cancellationToken = default)
    {
        // 局部变量 first：保存当前处理步骤所需的中间值。
        var first = await ReadNextFrameAsync(cancellationToken)
            .ConfigureAwait(false);
        if (!first.Flags.HasFlag(VirtualFrameFlags.Begin) ||
            first.Flags.HasFlag(VirtualFrameFlags.Continue))
            throw Protocol("A virtual message did not begin with a BEGIN frame.");

        // 局部变量 frames：保存当前处理步骤所需的中间值。
        var frames = new List<VirtualFrame> { first };
        // 局部变量 maximum：保存长度、数量或容量限制。
        var maximum = checked(
            (long)VirtualNative.MaxFramePayload * VirtualNative.OutboundSlotCount);
        long payloadSize = first.Payload.Length;
        // 局部变量 last：保存当前处理步骤所需的中间值。
        var last = first;
        while (!last.Flags.HasFlag(VirtualFrameFlags.End))
        {
            if (frames.Count >= VirtualNative.OutboundSlotCount)
                throw Protocol("Virtual message exceeds the driver frame capacity.");
            // 局部变量 next：保存当前处理步骤所需的中间值。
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
        return VirtualProtocol.Reassemble(frames);
    }
}

// 类型 VirtualFrameParser：集中表达该模块的相关数据和操作。
internal static class VirtualFrameParser
{
    // 方法 Parse：读取并解析输入数据，返回校验后的结果。
    internal static List<VirtualFrame> Parse(ReadOnlySpan<byte> input)
    {
        // 局部变量 result：保存操作返回的状态码或结果。
        var result = new List<VirtualFrame>();
        // 局部变量 offset：保存当前对象的编号、位置或唯一标识。
        var offset = 0;
        while (offset < input.Length)
        {
            // 局部变量 remaining：保存当前处理步骤所需的中间值。
            var remaining = input[offset..];
            if (remaining.Length < VirtualNative.FrameHeaderSize)
                throw Protocol("Short virtual frame header.");
            // 局部变量 magic：保存当前处理步骤所需的中间值。
            var magic = BinaryPrimitives.ReadUInt32LittleEndian(remaining);
            // 局部变量 recordSize：保存长度、数量或容量限制。
            var recordSize =
                checked((int)BinaryPrimitives.ReadUInt32LittleEndian(remaining[4..]));
            // 局部变量 flags：保存当前处理步骤所需的中间值。
            var flags =
                (VirtualFrameFlags)BinaryPrimitives.ReadUInt32LittleEndian(remaining[8..]);
            // 局部变量 payloadSize：保存长度、数量或容量限制。
            var payloadSize =
                checked((int)BinaryPrimitives.ReadUInt32LittleEndian(remaining[12..]));
            if (magic != VirtualNative.FrameMagic ||
                recordSize != VirtualNative.Align8(
                    VirtualNative.FrameHeaderSize + payloadSize) ||
                recordSize > remaining.Length ||
                payloadSize > VirtualNative.MaxFramePayload ||
                remaining[34] != 1 ||
                (flags & ~(VirtualFrameFlags.Begin |
                    VirtualFrameFlags.Continue |
                    VirtualFrameFlags.End)) != 0)
                throw Protocol($"Invalid virtual frame at offset {offset}.");
            // 局部变量 port：保存当前对象的编号、位置或唯一标识。
            var port = BinaryPrimitives.ReadUInt16LittleEndian(remaining[32..]);
            PortValidation.Number(port);
            result.Add(new VirtualFrame(
                BinaryPrimitives.ReadUInt64LittleEndian(remaining[16..]),
                BinaryPrimitives.ReadUInt64LittleEndian(remaining[24..]),
                port,
                flags,
                remaining.Slice(VirtualNative.FrameHeaderSize, payloadSize).ToArray()));
            offset += recordSize;
        }
        return result;
    }

    // 方法 Protocol：封装对应处理步骤，并集中管理其状态与错误边界。
    private static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);
}

// 类型 VirtualProtocol：集中表达该模块的相关数据和操作。
internal static class VirtualProtocol
{
    // 方法 BuildInjectionRecords：编码或写入目标数据结构。
    internal static List<byte[]> BuildInjectionRecords(
        ushort port,
        ulong writeId,
        ReadOnlySpan<byte> payload,
        int maximum)
    {
        PortValidation.Number(port);
        if (maximum <= 0)
            throw new ArgumentOutOfRangeException(nameof(maximum));
        // 局部变量 frameCount：保存长度、数量或容量限制。
        var frameCount = payload.Length == 0
            ? 1
            : (payload.Length + maximum - 1) / maximum;
        // 局部变量 records：保存当前处理步骤所需的中间值。
        var records = new List<byte[]>(frameCount);
        // 局部变量 offset：保存当前对象的编号、位置或唯一标识。
        var offset = 0;
        for (var index = 0; index < frameCount; index++)
        {
            // 局部变量 size：保存长度、数量或容量限制。
            var size = Math.Min(maximum, payload.Length - offset);
            // 局部变量 flags：保存当前处理步骤所需的中间值。
            var flags = index == 0
                ? VirtualFrameFlags.Begin
                : VirtualFrameFlags.Continue;
            if (index + 1 == frameCount)
                flags |= VirtualFrameFlags.End;
            // 局部变量 recordSize：保存长度、数量或容量限制。
            var recordSize =
                VirtualNative.Align8(VirtualNative.FrameHeaderSize + size);
            // 局部变量 record：保存当前处理的二进制数据或缓冲区。
            var record = new byte[recordSize];
            BinaryPrimitives.WriteUInt32LittleEndian(
                record, VirtualNative.FrameMagic);
            BinaryPrimitives.WriteUInt32LittleEndian(
                record.AsSpan(4), (uint)recordSize);
            BinaryPrimitives.WriteUInt32LittleEndian(
                record.AsSpan(8), (uint)flags);
            BinaryPrimitives.WriteUInt32LittleEndian(
                record.AsSpan(12), (uint)size);
            BinaryPrimitives.WriteUInt64LittleEndian(
                record.AsSpan(24), writeId);
            BinaryPrimitives.WriteUInt16LittleEndian(
                record.AsSpan(32), port);
            record[34] = 2;
            payload.Slice(offset, size)
                .CopyTo(record.AsSpan(VirtualNative.FrameHeaderSize));
            records.Add(record);
            offset += size;
        }
        return records;
    }

    // 方法 Reassemble：复制或组合数据并生成完整结果。
    internal static VirtualMessage Reassemble(IReadOnlyList<VirtualFrame> frames)
    {
        if (frames.Count == 0)
            throw Protocol("Virtual message has no frames.");
        // 局部变量 first：保存当前处理步骤所需的中间值。
        var first = frames[0];
        if (!first.Flags.HasFlag(VirtualFrameFlags.Begin) ||
            first.Flags.HasFlag(VirtualFrameFlags.Continue))
            throw Protocol("A virtual message did not begin with a BEGIN frame.");
        // 局部变量 maximum：保存长度、数量或容量限制。
        var maximum = checked(
            (long)VirtualNative.MaxFramePayload * VirtualNative.OutboundSlotCount);
        // 局部变量 payload：保存当前处理的二进制数据或缓冲区。
        using var payload = new MemoryStream();
        payload.Write(first.Payload);
        // 局部变量 previous：保存当前处理步骤所需的中间值。
        var previous = first;
        for (var index = 1; index < frames.Count; index++)
        {
            // 局部变量 frame：保存当前处理的二进制数据或缓冲区。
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

    // 方法 Protocol：封装对应处理步骤，并集中管理其状态与错误边界。
    private static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);
}


// 类型 VirtualPortIdentity：集中表达该模块的相关数据和操作。
internal static class VirtualPortIdentity
{
    // 字段 VirtualPortsKey：保存名称、路径或文本配置值。
    private const string VirtualPortsKey =
        @"SYSTEM\CurrentControlSet\Enum\COMVIRTUAL\PORT";
    // 字段 WaitObject0：保存当前处理步骤所需的中间值。
    private const uint WaitObject0 = 0;
    // 字段 WaitTimeout：保存超时或时间边界。
    private const uint WaitTimeout = 258;

    // 方法 FinalizeInstallation：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static void FinalizeInstallation(ushort port)
    {
        // 局部变量 wait：保存当前处理步骤所需的中间值。
        var wait = NativeMethods.CM_WaitNoPendingInstallEvents(10_000);
        if (wait is not (WaitObject0 or WaitTimeout))
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.NativeError,
                $"CM_WaitNoPendingInstallEvents failed with code {wait}.");

        // 局部变量 portName：保存名称、路径或文本配置值。
        var portName = $"COM{port}";
        // 局部变量 friendlyName：保存名称、路径或文本配置值。
        var friendlyName = $"com-virtual ({portName})";
        // 局部变量 deadline：保存超时或时间边界。
        var deadline = DateTime.UtcNow.AddSeconds(5);
        do
        {
            // 局部变量 ports：保存当前处理步骤所需的中间值。
            using var ports = Registry.LocalMachine.OpenSubKey(
                VirtualPortsKey, writable: false);
            if (ports is not null)
            {
                foreach (var instanceName in ports.GetSubKeyNames())
                {
                    // 局部变量 instance：保存当前处理步骤所需的中间值。
                    using var instance = ports.OpenSubKey(
                        instanceName, writable: true);
                    // 局部变量 parameters：保存当前处理步骤所需的中间值。
                    using var parameters = instance?.OpenSubKey(
                        "Device Parameters", writable: false);
                    if (!string.Equals(
                            parameters?.GetValue("PortName") as string,
                            portName,
                            StringComparison.OrdinalIgnoreCase))
                        continue;
                    instance!.SetValue(
                        "FriendlyName",
                        friendlyName,
                        RegistryValueKind.String);
                    return;
                }
            }
            Thread.Sleep(100);
        } while (DateTime.UtcNow < deadline);

        throw new SerialPortHelperException(
            SerialPortHelperErrorKind.Timeout,
            $"Timed out finalizing the device identity for {portName}.");
    }
}
