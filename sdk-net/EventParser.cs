using System.Buffers.Binary;
using System.Text;

namespace Laolaolulu.SerialPort;

internal static class EventParser
{
    internal static List<MonitorEvent> Parse(ReadOnlySpan<byte> input)
    {
        var events = new List<MonitorEvent>();
        var offset = 0;
        while (offset < input.Length)
        {
            var remaining = input[offset..];
            if (remaining.Length < MonitorNative.EventHeaderSize)
                throw Protocol("Short monitor event header.");

            var magic = BinaryPrimitives.ReadUInt32LittleEndian(remaining);
            var abi = BinaryPrimitives.ReadUInt16LittleEndian(remaining[4..]);
            var headerSize = BinaryPrimitives.ReadUInt16LittleEndian(remaining[6..]);
            var recordSize = BinaryPrimitives.ReadUInt32LittleEndian(remaining[8..]);
            var payloadSize = BinaryPrimitives.ReadUInt32LittleEndian(remaining[44..]);
            if (magic != MonitorNative.EventMagic ||
                abi != MonitorNative.AbiVersion ||
                headerSize != MonitorNative.EventHeaderSize ||
                recordSize < MonitorNative.EventHeaderSize ||
                recordSize > remaining.Length ||
                payloadSize > recordSize - headerSize)
                throw Protocol($"Invalid monitor event at offset {offset}.");

            var direction = remaining[36] switch
            {
                1 => MonitorDirection.Transmit,
                2 => MonitorDirection.Receive,
                _ => throw Protocol($"Invalid monitor direction at offset {offset}."),
            };
            events.Add(new MonitorEvent(
                BinaryPrimitives.ReadUInt64LittleEndian(remaining[16..]),
                BinaryPrimitives.ReadInt64LittleEndian(remaining[24..]),
                BinaryPrimitives.ReadUInt32LittleEndian(remaining[32..]),
                direction,
                BinaryPrimitives.ReadInt32LittleEndian(remaining[40..]),
                (MonitorEventFlags)BinaryPrimitives.ReadUInt32LittleEndian(remaining[12..]),
                BinaryPrimitives.ReadUInt32LittleEndian(remaining[48..]),
                ReadUtf16(remaining.Slice(52, MonitorNative.PortNameChars * 2)),
                remaining.Slice(headerSize, checked((int)payloadSize)).ToArray()));
            offset += checked((int)recordSize);
        }
        return events;
    }

    internal static string ReadUtf16(ReadOnlySpan<byte> bytes)
    {
        var length = 0;
        while (length < bytes.Length / 2 &&
               BinaryPrimitives.ReadUInt16LittleEndian(bytes[(length * 2)..]) != 0)
            length++;
        return Encoding.Unicode.GetString(bytes[..(length * 2)]);
    }

    private static SerialPortHelperException Protocol(string message) =>
        new(SerialPortHelperErrorKind.ProtocolError, message);
}
