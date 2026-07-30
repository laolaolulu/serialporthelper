// 文件职责：把监控驱动返回的二进制记录解析为托管事件对象。

using System.Buffers.Binary;
using System.Text;

namespace Laolaolulu.SerialPort;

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
