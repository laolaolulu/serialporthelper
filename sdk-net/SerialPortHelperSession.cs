// 文件职责：协调驱动检测、提权安装、服务启动以及两个用户态客户端的生命周期。

using Microsoft.Win32;
using System.ComponentModel;
using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;

namespace Laolaolulu.SerialPort;

// 类型 SerialPortHelperSession：集中表达该模块的相关数据和操作。
public sealed class SerialPortHelperSession : IAsyncDisposable, IDisposable
{
    // 字段 ToolService：保存对应的系统资源或同步对象句柄。
    private const string ToolService = "com-tool";
    // 字段 PortsClassKey：保存名称、路径或文本配置值。
    private const string PortsClassKey =
        @"SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}";
    // 字段 RootEnumKey：保存名称、路径或文本配置值。
    private const string RootEnumKey =
        @"SYSTEM\CurrentControlSet\Enum\ROOT";
    // 字段 VirtualBusHardwareId：保存当前对象的编号、位置或唯一标识。
    private const string VirtualBusHardwareId = @"ROOT\COMVIRTUAL_BUS";
    // 字段 _disposed：记录对应条件或生命周期状态。
    private int _disposed;

    // 属性 Monitor：向调用方公开对应的只读状态或客户端对象。
    public MonitorClient Monitor { get; }
    // 属性 VirtualPorts：向调用方公开对应的只读状态或客户端对象。
    public VirtualPortsClient VirtualPorts { get; }
    // 属性 InstallationChanged：向调用方公开对应的只读状态或客户端对象。
    public bool InstallationChanged { get; }
    // 属性 RestartRequired：向调用方公开对应的只读状态或客户端对象。
    public bool RestartRequired { get; }

    // 方法 SerialPortHelperSession：封装对应处理步骤，并集中管理其状态与错误边界。
    private SerialPortHelperSession(
        MonitorClient monitor,
        VirtualPortsClient virtualPorts,
        bool installationChanged,
        bool restartRequired)
    {
        Monitor = monitor;
        VirtualPorts = virtualPorts;
        InstallationChanged = installationChanged;
        RestartRequired = restartRequired;
    }

    // 方法 InitializeAsync：初始化所需资源和运行状态。
    public static async Task<SerialPortHelperSession> InitializeAsync(
        SerialPortHelperOptions? options = null,
        CancellationToken cancellationToken = default)
    {
        options ??= new SerialPortHelperOptions();
        ValidatePlatform();
        if (options.InitializationTimeout <= TimeSpan.Zero)
            throw new ArgumentOutOfRangeException(nameof(options.InitializationTimeout));

        // 局部变量 semaphore：保存当前处理步骤所需的中间值。
        using var semaphore = new Semaphore(
            1, 1, @"Global\laolaolulu.serialport.Initialize");
        // 局部变量 entered：保存当前处理步骤所需的中间值。
        var entered = await Task.Run(
            () => semaphore.WaitOne(options.InitializationTimeout),
            cancellationToken).ConfigureAwait(false);
        if (!entered)
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.Timeout,
                "Timed out waiting for the SDK initialization lock.");

        try
        {
            // 局部变量 installationChanged：记录对应条件或生命周期状态。
            var installationChanged = false;
            // 局部变量 restartRequired：记录对应条件或生命周期状态。
            var restartRequired = false;
            if (!IsInstallationComplete() || options.ForceReinstall)
            {
                if (!options.AutoInstall)
                    throw new SerialPortHelperException(
                        SerialPortHelperErrorKind.NotInstalled,
                        "The complete laolaolulu.serialport driver suite is not installed.");
                if (!IsTestSigningEnabled())
                    throw new SerialPortHelperException(
                        SerialPortHelperErrorKind.TestSigningRequired,
                        "Windows is not booted in Test Signing mode.");

                // 局部变量 exitCode：保存操作返回的状态码或结果。
                var exitCode = await InstallElevatedAsync(
                    options.ForceReinstall).ConfigureAwait(false);
                if (exitCode is not (0 or 3010))
                    throw new SerialPortHelperException(
                        SerialPortHelperErrorKind.InstallFailed,
                        $"Unified driver installer exited with code {exitCode}.");
                installationChanged = true;
                restartRequired = exitCode == 3010;
                if (!IsInstallationComplete())
                    throw new SerialPortHelperException(
                        SerialPortHelperErrorKind.InstallFailed,
                        "Installer exited without producing a complete driver suite.");
            }

            EnsureServiceRunning(ToolService, options.ServiceStartTimeout);
            MonitorClient? monitor = null;
            try
            {
                monitor = new MonitorClient(options.MonitorReadBufferSize);
                // 局部变量 virtualPorts：保存当前处理步骤所需的中间值。
                var virtualPorts =
                    new VirtualPortsClient(options.VirtualReadBufferSize);
                return new SerialPortHelperSession(
                    monitor,
                    virtualPorts,
                    installationChanged,
                    restartRequired);
            }
            catch
            {
                if (monitor is not null)
                    await monitor.DisposeAsync().ConfigureAwait(false);
                throw;
            }
        }
        catch (OperationCanceledException exception)
        {
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.Cancelled,
                "SDK initialization was cancelled.",
                innerException: exception);
        }
        finally
        {
            semaphore.Release();
        }
    }

    // 方法 IsInstallationComplete：检查输入或当前状态是否满足约束。
    private static bool IsInstallationComplete() =>
        ServiceExists(ToolService) &&
        IsMonitorFilterRegistered() &&
        VirtualRootExists();

    // 方法 VirtualRootExists：封装对应处理步骤，并集中管理其状态与错误边界。
    private static bool VirtualRootExists()
    {
        // 局部变量 root：保存当前处理步骤所需的中间值。
        using var root = Registry.LocalMachine.OpenSubKey(RootEnumKey);
        if (root is null)
            return false;
        foreach (var deviceName in root.GetSubKeyNames())
        {
            // 局部变量 device：保存对应的系统资源或同步对象句柄。
            using var device = root.OpenSubKey(deviceName);
            if (device is null)
                continue;
            foreach (var instanceName in device.GetSubKeyNames())
            {
                // 局部变量 instance：保存当前处理步骤所需的中间值。
                using var instance = device.OpenSubKey(instanceName);
                // 局部变量 hardwareIds：保存当前处理步骤所需的中间值。
                var hardwareIds = instance?.GetValue("HardwareID") as string[];
                if (hardwareIds?.Contains(
                        VirtualBusHardwareId,
                        StringComparer.OrdinalIgnoreCase) == true)
                    return true;
            }
        }
        return false;
    }

    // 方法 ServiceExists：封装对应处理步骤，并集中管理其状态与错误边界。
    private static bool ServiceExists(string name)
    {
        // 局部变量 manager：保存对应的系统资源或同步对象句柄。
        using var manager = NativeMethods.OpenSCManager(
            null, null, NativeConstants.ScManagerConnect);
        if (manager.IsInvalid)
            return false;
        // 局部变量 service：保存对应的系统资源或同步对象句柄。
        using var service = NativeMethods.OpenService(
            manager, name, NativeConstants.ServiceQueryStatus);
        return !service.IsInvalid;
    }

    // 方法 IsMonitorFilterRegistered：检查输入或当前状态是否满足约束。
    private static bool IsMonitorFilterRegistered()
    {
        // 局部变量 key：保存名称、路径或文本配置值。
        using var key = Registry.LocalMachine.OpenSubKey(PortsClassKey);
        // 局部变量 filters：保存当前处理步骤所需的中间值。
        var filters = key?.GetValue("UpperFilters") as string[];
        return filters?.Contains(
            ToolService, StringComparer.OrdinalIgnoreCase) == true;
    }

    // 方法 IsTestSigningEnabled：检查输入或当前状态是否满足约束。
    private static bool IsTestSigningEnabled()
    {
        // 局部变量 information：保存当前处理步骤所需的中间值。
        var information = new CodeIntegrityInformation {
            Length = (uint)Marshal.SizeOf<CodeIntegrityInformation>()
        };
        // 局部变量 status：保存操作返回的状态码或结果。
        var status = NativeMethods.NtQuerySystemInformation(
            103, ref information, information.Length, 0);
        return status == 0 && (information.Options & 0x2) != 0;
    }

    // 方法 EnsureServiceRunning：等待并确保目标状态已经就绪。
    private static void EnsureServiceRunning(string name, TimeSpan timeout)
    {
        // 局部变量 manager：保存对应的系统资源或同步对象句柄。
        using var manager = NativeMethods.OpenSCManager(
            null, null, NativeConstants.ScManagerConnect);
        if (manager.IsInvalid)
            ThrowServiceError("OpenSCManager");
        // 局部变量 queryService：保存对应的系统资源或同步对象句柄。
        using var queryService = NativeMethods.OpenService(
            manager,
            name,
            NativeConstants.ServiceQueryStatus);
        if (queryService.IsInvalid)
            ThrowServiceError($"OpenService({name})");

        // 局部变量 status：保存操作返回的状态码或结果。
        var status = QueryService(queryService);
        if (status.CurrentState == NativeConstants.ServiceRunning)
            return;
        queryService.Dispose();

        // 局部变量 service：保存对应的系统资源或同步对象句柄。
        using var service = NativeMethods.OpenService(
            manager,
            name,
            NativeConstants.ServiceQueryStatus | NativeConstants.ServiceStart);
        if (service.IsInvalid)
            ThrowServiceError($"OpenService({name})");
        status = QueryService(service);
        if (status.CurrentState == NativeConstants.ServiceRunning)
            return;
        if (status.CurrentState == NativeConstants.ServiceStopped &&
            !NativeMethods.StartService(service, 0, 0))
        {
            // 局部变量 error：保存操作返回的状态码或结果。
            var error = Marshal.GetLastWin32Error();
            if (error != NativeConstants.ErrorServiceAlreadyRunning)
                throw ServiceException($"StartService({name})", error);
        }

        // 局部变量 elapsed：保存超时或时间边界。
        var elapsed = Stopwatch.StartNew();
        while (elapsed.Elapsed < timeout)
        {
            Thread.Sleep(100);
            status = QueryService(service);
            if (status.CurrentState == NativeConstants.ServiceRunning)
                return;
            if (status.CurrentState == NativeConstants.ServiceStopped &&
                status.Win32ExitCode != 0)
                throw ServiceException(
                    $"{name} stopped with error {status.Win32ExitCode}",
                    (int)status.Win32ExitCode);
        }
        throw new SerialPortHelperException(
            SerialPortHelperErrorKind.ServiceStartFailed,
            $"Timed out waiting for {name} to start.");
    }

    // 方法 QueryService：查询并返回对应状态或标识值。
    private static ServiceStatusProcess QueryService(SafeServiceHandle service)
    {
        if (!NativeMethods.QueryServiceStatusEx(
                service,
                NativeConstants.ScStatusProcessInfo,
                out var status,
                (uint)Marshal.SizeOf<ServiceStatusProcess>(),
                out _))
            ThrowServiceError("QueryServiceStatusEx");
        return status;
    }

    // 方法 ThrowServiceError：封装对应处理步骤，并集中管理其状态与错误边界。
    private static void ThrowServiceError(string operation)
    {
        // 局部变量 error：保存操作返回的状态码或结果。
        var error = Marshal.GetLastWin32Error();
        throw ServiceException(operation, error);
    }

    // 方法 ServiceException：封装对应处理步骤，并集中管理其状态与错误边界。
    private static SerialPortHelperException ServiceException(
        string operation,
        int error) =>
        new(
            SerialPortHelperErrorKind.ServiceStartFailed,
            $"{operation}: {new Win32Exception(error).Message}",
            error);

    // 方法 InstallElevatedAsync：封装对应处理步骤，并集中管理其状态与错误边界。
    private static async Task<int> InstallElevatedAsync(bool forceReinstall)
    {
        // 局部变量 directory：保存当前处理步骤所需的中间值。
        var directory = ExtractAssets();
        try
        {
            // 局部变量 script：保存当前处理步骤所需的中间值。
            var script = Path.Combine(directory, "install.ps1");
            // 局部变量 command：保存当前处理步骤所需的中间值。
            var command =
                $"& '{Escape(script)}' -PackageDirectory '{Escape(directory)}' " +
                "-NonInteractive" +
                (forceReinstall ? " -ForceReinstall" : string.Empty);
            // 局部变量 encoded：保存当前处理步骤所需的中间值。
            var encoded =
                Convert.ToBase64String(Encoding.Unicode.GetBytes(command));
            // 局部变量 start：保存当前处理步骤所需的中间值。
            var start = new ProcessStartInfo {
                FileName = "powershell.exe",
                Arguments =
                    "-NoLogo -NoProfile -NonInteractive " +
                    "-ExecutionPolicy Bypass -EncodedCommand " + encoded,
                UseShellExecute = true,
                Verb = "runas",
                WindowStyle = ProcessWindowStyle.Normal,
            };
            Process process;
            try
            {
                process = Process.Start(start) ??
                    throw new InvalidOperationException("PowerShell did not start.");
            }
            catch (Win32Exception exception)
                when (exception.NativeErrorCode == NativeConstants.ErrorCancelled)
            {
                throw new SerialPortHelperException(
                    SerialPortHelperErrorKind.ElevationCancelled,
                    "The UAC elevation request was cancelled.",
                    exception.NativeErrorCode,
                    exception);
            }
            using (process)
            {
                await process.WaitForExitAsync().ConfigureAwait(false);
                return process.ExitCode;
            }
        }
        finally
        {
            try { Directory.Delete(directory, recursive: true); }
            catch { }
        }
    }

    // 方法 ExtractAssets：封装对应处理步骤，并集中管理其状态与错误边界。
    private static string ExtractAssets()
    {
        string[] assets = [
            "install.ps1",
            "uninstall.ps1",
            "restart-ports.ps1",
            "WDRLocalTestCert.cer",
            "com_tool.inf",
            "com_tool.sys",
            "com_tool.cat",
            "com_virtual.inf",
            "com_virtual.sys",
            "com_virtual.cat",
        ];
        // 局部变量 assembly：保存当前处理步骤所需的中间值。
        var assembly = typeof(SerialPortHelperSession).Assembly;
        // 局部变量 directory：保存当前处理步骤所需的中间值。
        var directory = Path.Combine(
            Path.GetTempPath(),
            "laolaolulu.serialport",
            Convert.ToHexString(RandomNumberGenerator.GetBytes(12)));
        Directory.CreateDirectory(directory);
        foreach (var asset in assets)
        {
            // 局部变量 target：保存当前处理步骤所需的中间值。
            var target = Path.Combine(
                directory, asset.Replace('/', Path.DirectorySeparatorChar));
            Directory.CreateDirectory(Path.GetDirectoryName(target)!);
            // 局部变量 resource：保存当前处理步骤所需的中间值。
            var resource =
                "Laolaolulu.SerialPort.DriverAssets." + asset.Replace('/', '.');
            // 局部变量 input：保存当前处理的二进制数据或缓冲区。
            using var input = assembly.GetManifestResourceStream(resource) ??
                throw new SerialPortHelperException(
                    SerialPortHelperErrorKind.InstallFailed,
                    $"Embedded asset {asset} is missing.");
            // 局部变量 output：保存当前处理的二进制数据或缓冲区。
            using var output = File.Create(target);
            input.CopyTo(output);
        }
        return directory;
    }

    // 方法 Escape：封装对应处理步骤，并集中管理其状态与错误边界。
    private static string Escape(string value) =>
        value.Replace("'", "''", StringComparison.Ordinal);

    // 方法 ValidatePlatform：检查输入或当前状态是否满足约束。
    private static void ValidatePlatform()
    {
        if (!OperatingSystem.IsWindows() ||
            RuntimeInformation.ProcessArchitecture != Architecture.X64)
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.UnsupportedPlatform,
                "laolaolulu.serialport supports Windows x64 processes only.");
    }

    // 方法 Dispose：释放持有的句柄、内存或同步资源。
    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            VirtualPorts.Dispose();
            Monitor.Dispose();
        }
    }

    // 方法 DisposeAsync：释放持有的句柄、内存或同步资源。
    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            VirtualPorts.Dispose();
            await Monitor.DisposeAsync().ConfigureAwait(false);
        }
    }
}
