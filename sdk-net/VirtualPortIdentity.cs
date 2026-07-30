// 文件职责：在即插即用安装完成后修正虚拟 COM 设备的友好名称。

using Microsoft.Win32;

namespace Laolaolulu.SerialPort;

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
