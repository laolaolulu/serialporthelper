using Microsoft.Win32;
using System.ComponentModel;
using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;

namespace SerialPort.Helper;

public sealed class SerialPortHelperSession : IAsyncDisposable, IDisposable
{
    private const string MonitorService = "com-monitor";
    private const string VirtualBusService = "com-virtual";
    private const string PortsClassKey =
        @"SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}";
    private const string VirtualRootKey =
        @"SYSTEM\CurrentControlSet\Enum\ROOT\COMVIRTUAL_BUS";
    private int _disposed;

    public MonitorClient Monitor { get; }
    public VirtualPortsClient VirtualPorts { get; }
    public bool InstallationChanged { get; }
    public bool RestartRequired { get; }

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

    public static async Task<SerialPortHelperSession> InitializeAsync(
        SerialPortHelperOptions? options = null,
        CancellationToken cancellationToken = default)
    {
        options ??= new SerialPortHelperOptions();
        ValidatePlatform();
        if (options.InitializationTimeout <= TimeSpan.Zero)
            throw new ArgumentOutOfRangeException(nameof(options.InitializationTimeout));

        using var semaphore = new Semaphore(
            1, 1, @"Global\SerialPort.Helper.Initialize");
        var entered = await Task.Run(
            () => semaphore.WaitOne(options.InitializationTimeout),
            cancellationToken).ConfigureAwait(false);
        if (!entered)
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.Timeout,
                "Timed out waiting for the SDK initialization lock.");

        try
        {
            var installationChanged = false;
            var restartRequired = false;
            if (!IsInstallationComplete() || options.ForceReinstall)
            {
                if (!options.AutoInstall)
                    throw new SerialPortHelperException(
                        SerialPortHelperErrorKind.NotInstalled,
                        "The complete SerialPort.Helper driver suite is not installed.");
                if (!IsTestSigningEnabled())
                    throw new SerialPortHelperException(
                        SerialPortHelperErrorKind.TestSigningRequired,
                        "Windows is not booted in Test Signing mode.");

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

            EnsureServiceRunning(MonitorService, options.ServiceStartTimeout);
            MonitorClient? monitor = null;
            try
            {
                monitor = new MonitorClient(options.MonitorReadBufferSize);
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

    private static bool IsInstallationComplete() =>
        ServiceExists(MonitorService) &&
        ServiceExists(VirtualBusService) &&
        IsMonitorFilterRegistered() &&
        VirtualRootExists();

    private static bool VirtualRootExists()
    {
        using var key = Registry.LocalMachine.OpenSubKey(VirtualRootKey);
        return key is not null;
    }

    private static bool ServiceExists(string name)
    {
        using var manager = NativeMethods.OpenSCManager(
            null, null, NativeConstants.ScManagerConnect);
        if (manager.IsInvalid)
            return false;
        using var service = NativeMethods.OpenService(
            manager, name, NativeConstants.ServiceQueryStatus);
        return !service.IsInvalid;
    }

    private static bool IsMonitorFilterRegistered()
    {
        using var key = Registry.LocalMachine.OpenSubKey(PortsClassKey);
        var filters = key?.GetValue("UpperFilters") as string[];
        return filters?.Contains(
            MonitorService, StringComparer.OrdinalIgnoreCase) == true;
    }

    private static bool IsTestSigningEnabled()
    {
        var information = new CodeIntegrityInformation {
            Length = (uint)Marshal.SizeOf<CodeIntegrityInformation>()
        };
        var status = NativeMethods.NtQuerySystemInformation(
            103, ref information, information.Length, 0);
        return status == 0 && (information.Options & 0x2) != 0;
    }

    private static void EnsureServiceRunning(string name, TimeSpan timeout)
    {
        using var manager = NativeMethods.OpenSCManager(
            null, null, NativeConstants.ScManagerConnect);
        if (manager.IsInvalid)
            ThrowServiceError("OpenSCManager");
        using var service = NativeMethods.OpenService(
            manager,
            name,
            NativeConstants.ServiceQueryStatus | NativeConstants.ServiceStart);
        if (service.IsInvalid)
            ThrowServiceError($"OpenService({name})");

        var status = QueryService(service);
        if (status.CurrentState == NativeConstants.ServiceRunning)
            return;
        if (status.CurrentState == NativeConstants.ServiceStopped &&
            !NativeMethods.StartService(service, 0, 0))
        {
            var error = Marshal.GetLastWin32Error();
            if (error != NativeConstants.ErrorServiceAlreadyRunning)
                throw ServiceException($"StartService({name})", error);
        }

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

    private static void ThrowServiceError(string operation)
    {
        var error = Marshal.GetLastWin32Error();
        throw ServiceException(operation, error);
    }

    private static SerialPortHelperException ServiceException(
        string operation,
        int error) =>
        new(
            SerialPortHelperErrorKind.ServiceStartFailed,
            $"{operation}: {new Win32Exception(error).Message}",
            error);

    private static async Task<int> InstallElevatedAsync(bool forceReinstall)
    {
        var directory = ExtractAssets();
        try
        {
            var script = Path.Combine(directory, "install.ps1");
            var command =
                $"& '{Escape(script)}' -PackageDirectory '{Escape(directory)}' " +
                "-NonInteractive" +
                (forceReinstall ? " -ForceReinstall" : string.Empty);
            var encoded =
                Convert.ToBase64String(Encoding.Unicode.GetBytes(command));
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

    private static string ExtractAssets()
    {
        string[] assets = [
            "install.ps1",
            "uninstall.ps1",
            "restart-ports.ps1",
            "driver-test.cer",
            "drivers/monitor/com_monitor.inf",
            "drivers/monitor/com_monitor.sys",
            "drivers/monitor/com_monitor.cat",
            "drivers/virtual/com_virtual_bus.inf",
            "drivers/virtual/com_virtual.sys",
            "drivers/virtual/com_virtual_bus.cat",
            "drivers/virtual/com_virtual_port.inf",
            "drivers/virtual/com_virtual_port.sys",
            "drivers/virtual/com_virtual_port.cat",
        ];
        var assembly = typeof(SerialPortHelperSession).Assembly;
        var directory = Path.Combine(
            Path.GetTempPath(),
            "SerialPort.Helper",
            Convert.ToHexString(RandomNumberGenerator.GetBytes(12)));
        Directory.CreateDirectory(directory);
        foreach (var asset in assets)
        {
            var target = Path.Combine(
                directory, asset.Replace('/', Path.DirectorySeparatorChar));
            Directory.CreateDirectory(Path.GetDirectoryName(target)!);
            var resource =
                "SerialPort.Helper.DriverAssets." + asset.Replace('/', '.');
            using var input = assembly.GetManifestResourceStream(resource) ??
                throw new SerialPortHelperException(
                    SerialPortHelperErrorKind.InstallFailed,
                    $"Embedded asset {asset} is missing.");
            using var output = File.Create(target);
            input.CopyTo(output);
        }
        return directory;
    }

    private static string Escape(string value) =>
        value.Replace("'", "''", StringComparison.Ordinal);

    private static void ValidatePlatform()
    {
        if (!OperatingSystem.IsWindows() ||
            RuntimeInformation.ProcessArchitecture != Architecture.X64)
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.UnsupportedPlatform,
                "SerialPort.Helper supports Windows x64 processes only.");
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            VirtualPorts.Dispose();
            Monitor.Dispose();
        }
    }

    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            VirtualPorts.Dispose();
            await Monitor.DisposeAsync().ConfigureAwait(false);
        }
    }
}
