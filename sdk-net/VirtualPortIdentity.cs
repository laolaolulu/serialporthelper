using Microsoft.Win32;

namespace Laolaolulu.SerialPort;

internal static class VirtualPortIdentity
{
    private const string VirtualPortsKey =
        @"SYSTEM\CurrentControlSet\Enum\COMVIRTUAL\PORT";
    private const uint WaitObject0 = 0;
    private const uint WaitTimeout = 258;

    internal static void FinalizeInstallation(ushort port)
    {
        var wait = NativeMethods.CM_WaitNoPendingInstallEvents(10_000);
        if (wait is not (WaitObject0 or WaitTimeout))
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.NativeError,
                $"CM_WaitNoPendingInstallEvents failed with code {wait}.");

        var portName = $"COM{port}";
        var friendlyName = $"com-virtual ({portName})";
        var deadline = DateTime.UtcNow.AddSeconds(5);
        do
        {
            using var ports = Registry.LocalMachine.OpenSubKey(
                VirtualPortsKey, writable: false);
            if (ports is not null)
            {
                foreach (var instanceName in ports.GetSubKeyNames())
                {
                    using var instance = ports.OpenSubKey(
                        instanceName, writable: true);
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
