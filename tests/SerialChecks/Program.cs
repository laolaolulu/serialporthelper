using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
using Laolaolulu.SerialPort;
using static Laolaolulu.SerialPort.SerialPortHelperErrorKind;

static void Check(bool ok, string name)
{
    if (!ok) throw new InvalidDataException(name);
    Console.WriteLine($"PASS {name}");
}

static void Reject(Action call, SerialPortHelperErrorKind expected, string name)
{
    try { call(); }
    catch (SerialPortHelperException e) when (e.Kind == expected)
    {
        Console.WriteLine($"PASS {name}");
        return;
    }
    throw new InvalidDataException(name);
}

Check(PortValidation.Normalize("com1") == "COM1", "lowercase");
Check(PortValidation.Normalize("COM256") == "COM256", "upper limit");
foreach (var name in new[] { "COM0", "COM01", "COM257", "COM1 ", "LPT1" })
    Reject(() => PortValidation.Normalize(name), InvalidPort, name);
Reject(() => EventParser.Parse([1]), ProtocolError, "short event");
Reject(() => EventParser.Parse(new byte[112]), ProtocolError, "bad event magic");
Reject(() => VirtualFrameParser.Parse([1]), ProtocolError, "short frame");
Reject(() => VirtualFrameParser.Parse(new byte[40]), ProtocolError, "bad frame magic");
Check(VirtualProtocol.BuildInjectionRecords(1, 1, [], 2).Count == 1, "empty injection");
Check(VirtualProtocol.BuildInjectionRecords(1, 1, [1,2,3], 2).Count == 2, "split injection");
var first = new VirtualFrame(1, 7, 1, VirtualFrameFlags.Begin, [0,255]);
var last = new VirtualFrame(2, 7, 1, VirtualFrameFlags.Continue | VirtualFrameFlags.End, [3]);
Check(VirtualProtocol.Reassemble([first,last]).Payload.SequenceEqual(new byte[]{0,255,3}), "binary reassembly");
Reject(() => VirtualProtocol.Reassemble([first,last with { WriteId = 8 }]), ProtocolError, "mixed writes");

if (!args.Contains("--live")) return 0;
SerialPortHelperSession session;
try
{
    session = await SerialPortHelperSession.InitializeAsync(new() { AutoInstall = false });
}
catch (SerialPortHelperException e) when (e.Kind == NotInstalled)
{
    Console.Error.WriteLine("BLOCKED: drivers not installed");
    return 2;
}
await using var owner = session;
var v = session.VirtualPorts;
var m = session.Monitor;
var before = v.QueryPorts();
var existingNames = new HashSet<string>(
    m.QueryPorts().Select(p => p.Name).Concat(before.Select(p => p.Name)),
    StringComparer.OrdinalIgnoreCase);
ushort requestedPort = 0;
for (ushort candidate = 200; candidate <= 250; candidate++)
{
    if (!existingNames.Contains($"COM{candidate}"))
    {
        requestedPort = candidate;
        break;
    }
}
Check(requestedPort != 0, "find free requested port");
var port = v.CreatePort(requestedPort);
try
{
    Check(port.Port == requestedPort && port.Name == $"COM{requestedPort}", "create requested port");
    Check(!before.Any(p => p.Port == port.Port) && v.QueryPorts().Any(p => p.Port == port.Port), "create/query");
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
    var ct = deadline.Token;
    while (!m.QueryPorts().Any(p => p.Name == port.Name && p.Present))
        await Task.Delay(100, ct);
    m.AddPort(port.Name);
    try
    {
        Check(m.QueryPorts().Any(p => p.Name == port.Name && p.Monitoring), "monitor enabled");
        await using var stream = new FileStream(@"\\.\" + port.Name, FileMode.Open, FileAccess.ReadWrite, FileShare.None, 1, true);
        SerialWin32.VerifyStandardSerialConfig(stream.SafeFileHandle);
        Console.WriteLine("PASS standard serial DCB/timeouts");
        byte[] data = [0, 42, 255, 13, 10];
        async Task Inject(VirtualDataChannel channel)
        {
            await channel.WriteAsync(port.Port, data, ct);
            var received = new byte[data.Length];
            await stream.ReadExactlyAsync(received, ct);
            Check(received.SequenceEqual(data), "injection " + channel.GetType().Name);
        }
        bool Matches(MonitorEvent e, MonitorDirection dir) =>
            e.PortName == port.Name && e.Direction == dir && e.Payload.SequenceEqual(data);
        await using (var frames = v.OpenFrameChannel())
        {
            Reject(() => { using var other = v.OpenMessageChannel(); }, DataChannelInUse, "exclusive channel");
            await stream.WriteAsync(data, ct);
            var frame = await frames.ReadFrameAsync(ct);
            Check(frame.Port == port.Port && frame.Payload.SequenceEqual(data), "frame");
            while (!Matches(m.ReadEvent(ct), MonitorDirection.Transmit)) ct.ThrowIfCancellationRequested();
            Console.WriteLine("PASS sync TX");
            await Inject(frames);
            while (!Matches(await m.ReadEventAsync(ct), MonitorDirection.Receive)) ct.ThrowIfCancellationRequested();
            Console.WriteLine("PASS async RX");
        }
        await using var messages = v.OpenMessageChannel();
        await stream.WriteAsync(data, ct);
        var message = await messages.ReadMessageAsync(ct);
        Check(message.Port == port.Port && message.Payload.SequenceEqual(data), "message");
        await Inject(messages);
        await foreach (var e in m.ReadEventsAsync(ct))
            if (Matches(e, MonitorDirection.Transmit)) { Console.WriteLine("PASS event stream"); break; }
    }
    finally { m.RemovePort(port.Name); }
    Check(!m.QueryPorts().Any(p => p.Name == port.Name && p.Monitoring), "monitor removed");
}
finally { v.RemovePort(port.Port); }
Check(!v.QueryPorts().Any(p => p.Port == port.Port), "virtual port removed");

// 验证不传串口号时删除所有虚拟串口
var batch1 = v.CreatePort();
var batch2 = v.CreatePort();
try
{
    var listed = v.QueryPorts();
    Check(listed.Any(p => p.Port == batch1.Port) && listed.Any(p => p.Port == batch2.Port), "query multiple virtual ports");
    v.RemovePort();
    Check(v.QueryPorts().Count == 0, "remove all virtual ports");
}
finally
{
    if (v.QueryPorts().Count > 0)
        v.RemovePort();
}
return 0;

static class SerialWin32
{
    [StructLayout(LayoutKind.Sequential)]
    private struct Dcb
    {
        public uint DCBlength;
        public uint BaudRate;
        public uint Flags;
        public ushort wReserved;
        public ushort XonLim;
        public ushort XoffLim;
        public byte ByteSize;
        public byte Parity;
        public byte StopBits;
        public byte XonChar;
        public byte XoffChar;
        public byte ErrorChar;
        public byte EofChar;
        public byte EvtChar;
        public ushort wReserved1;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct CommTimeouts
    {
        public uint ReadIntervalTimeout;
        public uint ReadTotalTimeoutMultiplier;
        public uint ReadTotalTimeoutConstant;
        public uint WriteTotalTimeoutMultiplier;
        public uint WriteTotalTimeoutConstant;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetCommState(SafeFileHandle hFile, ref Dcb lpDCB);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetCommState(SafeFileHandle hFile, ref Dcb lpDCB);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetCommTimeouts(SafeFileHandle hFile, ref CommTimeouts lpCommTimeouts);

    public static void VerifyStandardSerialConfig(SafeFileHandle handle)
    {
        var dcb = new Dcb { DCBlength = (uint)Marshal.SizeOf<Dcb>() };
        if (!GetCommState(handle, ref dcb))
            throw new InvalidDataException($"GetCommState failed: {Marshal.GetLastWin32Error()}");
        dcb.BaudRate = 115200;
        dcb.ByteSize = 8;
        dcb.Parity = 0;
        dcb.StopBits = 0;
        if (!SetCommState(handle, ref dcb))
            throw new InvalidDataException($"SetCommState failed: {Marshal.GetLastWin32Error()}");
        var readback = new Dcb { DCBlength = (uint)Marshal.SizeOf<Dcb>() };
        if (!GetCommState(handle, ref readback) || readback.BaudRate != 115200 || readback.ByteSize != 8)
            throw new InvalidDataException("GetCommState readback mismatch");
        var timeouts = new CommTimeouts { ReadTotalTimeoutConstant = 2000, WriteTotalTimeoutConstant = 2000 };
        if (!SetCommTimeouts(handle, ref timeouts))
            throw new InvalidDataException($"SetCommTimeouts failed: {Marshal.GetLastWin32Error()}");
    }
}


