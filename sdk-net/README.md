# SerialPort.Monitor

Windows x64 .NET 8 SDK for the `com-monitor` KMDF serial-port filter.

```csharp
using SerialPort.Monitor;

await using var monitor = await SerialPortMonitor.InitializeAsync();
monitor.AddPort("COM3");

await foreach (var item in monitor.ReadEventsAsync())
    Console.WriteLine($"{item.PortName} {item.Direction} {item.Payload.Length}");
```

Initialization installs the bundled driver with UAC only when it is absent, starts
the kernel service, opens `\\.\com-monitor`, and validates ABI version 1. Existing
Ports devices are not restarted automatically; inspect `DeviceRestartRecommended`
and restart affected devices or Windows when appropriate.
