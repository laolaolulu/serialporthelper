// 文件职责：演示或构建 C# SDK 的主要使用流程。

using Laolaolulu.SerialPort;
using System.Text;

try
{
    await using var session = await SerialPortHelperSession.InitializeAsync();
    // 局部变量 created：保存当前处理步骤所需的中间值。
    var created = session.VirtualPorts.CreatePort(
        args.Length == 0 ? null : ushort.Parse(args[0]));
    session.Monitor.AddPort(created.Name);

    Console.WriteLine(
        $"Created {created.Name}; restart required: {session.RestartRequired}");
    await using var data = session.VirtualPorts.OpenMessageChannel();
    await data.WriteAsync(
        created.Port,
        Encoding.UTF8.GetBytes("hello from laolaolulu.serialport"));

    // 局部变量 cancellation：保存当前处理步骤所需的中间值。
    using var cancellation = new CancellationTokenSource();
    Console.CancelKeyPress += (_, eventArgs) =>
    {
        eventArgs.Cancel = true;
        cancellation.Cancel();
    };
    await foreach (var item in session.Monitor.ReadEventsAsync(cancellation.Token))
        Console.WriteLine(
            $"#{item.Sequence} {item.PortName} {item.Direction} " +
            Convert.ToHexString(item.Payload));
}
catch (SerialPortHelperException exception)
{
    Console.Error.WriteLine($"{exception.Kind}: {exception.Message}");
    return 1;
}

return 0;
