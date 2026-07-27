using System.Buffers.Binary;
using SerialPort.Monitor;
using Xunit;

namespace SerialPort.Monitor.Tests;

public sealed class EventParserTests
{
    [Fact]
    public void ParsesMultipleFrames()
    {
        var input = Frame([1, 2]).Concat(Frame([3])).ToArray();

        var events = EventParser.Parse(input);

        Assert.Equal(2, events.Count);
        Assert.Equal("COM3", events[0].PortName);
        Assert.Equal(MonitorDirection.Transmit, events[0].Direction);
        Assert.Equal([1, 2], events[0].Payload);
    }

    [Fact]
    public void RejectsShortFrame()
    {
        var error = Assert.Throws<MonitorException>(
            () => EventParser.Parse(new byte[10]));
        Assert.Equal(MonitorErrorKind.ProtocolError, error.Kind);
    }

    [Fact]
    public void RejectsRecordBeyondBuffer()
    {
        var input = Frame([]);
        BinaryPrimitives.WriteUInt32LittleEndian(input.AsSpan(8), uint.MaxValue);
        Assert.Throws<MonitorException>(() => EventParser.Parse(input));
    }

    [Fact]
    public void IoctlValuesMatchDriverAbi()
    {
        Assert.Equal(0x83376000u, NativeConstants.IoctlGetVersion);
        Assert.Equal(0x8337A004u, NativeConstants.IoctlAddPort);
        Assert.Equal(0x8337A008u, NativeConstants.IoctlRemovePort);
        Assert.Equal(0x8337600Cu, NativeConstants.IoctlQueryPorts);
    }

    private static byte[] Frame(byte[] payload)
    {
        var value = new byte[NativeConstants.EventHeaderSize + payload.Length];
        BinaryPrimitives.WriteUInt32LittleEndian(value, NativeConstants.EventMagic);
        BinaryPrimitives.WriteUInt16LittleEndian(value.AsSpan(4), NativeConstants.AbiVersion);
        BinaryPrimitives.WriteUInt16LittleEndian(
            value.AsSpan(6), NativeConstants.EventHeaderSize);
        BinaryPrimitives.WriteUInt32LittleEndian(
            value.AsSpan(8), (uint)value.Length);
        BinaryPrimitives.WriteUInt64LittleEndian(value.AsSpan(16), 7);
        value[36] = 1;
        BinaryPrimitives.WriteUInt32LittleEndian(value.AsSpan(44), (uint)payload.Length);
        BinaryPrimitives.WriteUInt32LittleEndian(value.AsSpan(48), (uint)payload.Length);
        "COM3".AsSpan().CopyTo(
            System.Runtime.InteropServices.MemoryMarshal.Cast<byte, char>(
                value.AsSpan(52, 8)));
        payload.CopyTo(value, NativeConstants.EventHeaderSize);
        return value;
    }
}
