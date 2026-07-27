using SerialPort.Monitor;

try
{
    await using var monitor = await SerialPortMonitor.InitializeAsync();
    monitor.AddPort("COM3");

    Console.WriteLine(
        $"ABI {monitor.Version.AbiVersion}; restart recommended: " +
        monitor.DeviceRestartRecommended);

    while (!monitor.QueryPorts().Any(
               port => port.Name == "COM3" && port.Present && port.Monitoring))
    {
        Console.WriteLine("Waiting for COM3 to attach...");
        await Task.Delay(500);
    }

    await foreach (var item in monitor.ReadEventsAsync())
        Console.WriteLine(
            $"#{item.Sequence} {item.PortName} {item.Direction} " +
            $"{item.Payload.Length}/{item.OriginalSize} byte(s)");
}
catch (MonitorException exception)
{
    Console.Error.WriteLine($"{exception.Kind}: {exception.Message}");
    return 1;
}

return 0;
