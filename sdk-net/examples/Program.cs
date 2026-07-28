using SerialPort.Monitor;

var portName = args.Length == 0 ? "COM3" : args[0].ToUpperInvariant();

try
{
    await using var monitor = await SerialPortMonitor.InitializeAsync();
    monitor.AddPort(portName);

    Console.WriteLine(
        $"ABI {monitor.Version.AbiVersion}; restart recommended: " +
        monitor.DeviceRestartRecommended);

    while (!monitor.QueryPorts().Any(
               port => port.Name == portName && port.Present && port.Monitoring))
    {
        Console.WriteLine($"Waiting for {portName} to attach...");
        await Task.Delay(500);
    }

    await foreach (var item in monitor.ReadEventsAsync())
    {
        var hex = Convert.ToHexString(item.Payload);
        var ascii = new string(item.Payload
            .Select(value => value is >= 0x20 and <= 0x7E ? (char)value : '.')
            .ToArray());
        Console.WriteLine(
            $"#{item.Sequence} {item.PortName} {item.Direction} " +
            $"{item.Payload.Length}/{item.OriginalSize} byte(s) " +
            $"HEX={hex} ASCII={ascii}");
    }
}
catch (MonitorException exception)
{
    Console.Error.WriteLine($"{exception.Kind}: {exception.Message}");
    return 1;
}

return 0;
