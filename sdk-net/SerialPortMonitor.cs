using Microsoft.Win32;
using Microsoft.Win32.SafeHandles;
using System.Buffers.Binary;
using System.ComponentModel;
using System.Diagnostics;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;

namespace SerialPort.Monitor;

public sealed class SerialPortMonitor : IAsyncDisposable, IDisposable
{
    private const string ServiceName = "com-monitor";
    private const string DevicePath = @"\\.\com-monitor";
    private const string ClassKey =
        @"SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}";
    private readonly SafeFileHandle _controlHandle;
    private readonly FileStream _stream;
    private readonly int _readBufferSize;
    private List<MonitorEvent> _pendingEvents = [];
    private int _disposed;

    public DriverVersion Version { get; }
    public bool InstalledNow { get; }
    public bool ServiceStartedNow { get; }
    public bool DeviceRestartRecommended { get; }

    private SerialPortMonitor(
        SafeFileHandle controlHandle,
        SafeFileHandle readHandle,
        DriverVersion version,
        bool installedNow,
        bool serviceStartedNow,
        bool deviceRestartRecommended,
        int readBufferSize)
    {
        _controlHandle = controlHandle;
        _stream = new FileStream(readHandle, FileAccess.ReadWrite, readBufferSize, isAsync: true);
        Version = version;
        InstalledNow = installedNow;
        ServiceStartedNow = serviceStartedNow;
        DeviceRestartRecommended = deviceRestartRecommended;
        _readBufferSize = readBufferSize;
    }

    public static async Task<SerialPortMonitor> InitializeAsync(
        MonitorOptions? options = null,
        CancellationToken cancellationToken = default)
    {
        options ??= new MonitorOptions();
        ValidatePlatform();
        if (options.ReadBufferSize < NativeConstants.EventHeaderSize)
            throw new ArgumentOutOfRangeException(nameof(options.ReadBufferSize));

        using var semaphore = new Semaphore(
            initialCount: 1,
            maximumCount: 1,
            name: @"Global\SerialPort.Monitor.Initialize");
        var entered = false;
        try
        {
            entered = await WaitSemaphoreAsync(
                semaphore, options.InitializationTimeout, cancellationToken).ConfigureAwait(false);
            if (!entered)
                throw new TimeoutException("Timed out waiting for SDK initialization lock.");

            var installedNow = false;
            var serviceExists = ServiceExists();
            var filterRegistered = IsUpperFilterRegistered();
            var complete = serviceExists && filterRegistered;
            if (!complete)
            {
                if (serviceExists || filterRegistered)
                    throw new MonitorException(
                        MonitorErrorKind.InstallFailed,
                        "A partial driver installation was detected; repair it explicitly before initializing.");
                if (!options.AutoInstall)
                    throw new MonitorException(
                        MonitorErrorKind.NotInstalled, "com-monitor is not installed.");
                if (!IsTestSigningEnabled())
                    throw new MonitorException(
                        MonitorErrorKind.TestSigningRequired,
                        "Windows is not booted in Test Signing mode. Enable it and restart Windows.");

                await InstallElevatedAsync().ConfigureAwait(false);
                if (!IsInstallationComplete())
                    throw new MonitorException(
                        MonitorErrorKind.InstallFailed,
                        "The installer exited without producing a complete driver installation.");
                installedNow = true;
            }

            var serviceStartedNow = EnsureServiceRunning(options.ServiceStartTimeout);
            var controlHandle = NativeMethods.CreateFile(
                DevicePath,
                NativeConstants.GenericRead | NativeConstants.GenericWrite,
                NativeConstants.FileShareRead | NativeConstants.FileShareWrite,
                0,
                NativeConstants.OpenExisting,
                0,
                0);
            if (controlHandle.IsInvalid)
            {
                var error = Marshal.GetLastWin32Error();
                controlHandle.Dispose();
                throw new MonitorException(
                    MonitorErrorKind.DeviceOpenFailed,
                    new Win32Exception(error).Message,
                    error);
            }

            try
            {
                var version = QueryVersion(controlHandle);
                if (version.AbiVersion != NativeConstants.AbiVersion ||
                    version.EventHeaderSize != NativeConstants.EventHeaderSize)
                    throw new MonitorException(
                        MonitorErrorKind.AbiMismatch,
                        $"Driver ABI {version.AbiVersion}/{version.EventHeaderSize} is incompatible.");

                var readHandle = NativeMethods.CreateFile(
                    DevicePath,
                    NativeConstants.GenericRead | NativeConstants.GenericWrite,
                    NativeConstants.FileShareRead | NativeConstants.FileShareWrite,
                    0,
                    NativeConstants.OpenExisting,
                    NativeConstants.FileFlagOverlapped,
                    0);
                if (readHandle.IsInvalid)
                {
                    var error = Marshal.GetLastWin32Error();
                    readHandle.Dispose();
                    throw new MonitorException(
                        MonitorErrorKind.DeviceOpenFailed,
                        new Win32Exception(error).Message,
                        error);
                }

                return new SerialPortMonitor(
                    controlHandle, readHandle, version, installedNow, serviceStartedNow,
                    installedNow, options.ReadBufferSize);
            }
            catch
            {
                controlHandle.Dispose();
                throw;
            }
        }
        finally
        {
            if (entered)
                semaphore.Release();
        }
    }

    public void AddPort(string portName) => ChangePort(portName, true);
    public void RemovePort(string portName) => ChangePort(portName, false);

    public unsafe IReadOnlyList<PortStatus> QueryPorts()
    {
        ThrowIfDisposed();
        var output = new byte[8 + NativeConstants.MaxPorts * 68];
        fixed (byte* outputPointer = output)
            Ioctl(NativeConstants.IoctlQueryPorts, null, 0, outputPointer, (uint)output.Length);

        var count = BinaryPrimitives.ReadUInt32LittleEndian(output);
        if (count > NativeConstants.MaxPorts)
            throw new MonitorException(MonitorErrorKind.ProtocolError, "Invalid port count.");

        var result = new List<PortStatus>((int)count);
        for (var i = 0; i < count; i++)
        {
            var entry = output.AsSpan(8 + i * 68, 68);
            result.Add(new PortStatus(
                EventParser.ReadUtf16(entry[..64]).ToUpperInvariant(),
                entry[64] != 0,
                entry[65] != 0));
        }
        return result;
    }

    public async ValueTask<MonitorEvent> ReadEventAsync(
        CancellationToken cancellationToken = default)
    {
        ThrowIfDisposed();
        if (_pendingEvents.Count != 0)
        {
            var first = _pendingEvents[0];
            _pendingEvents.RemoveAt(0);
            return first;
        }

        var buffer = new byte[_readBufferSize];
        var read = await _stream.ReadAsync(buffer, cancellationToken).ConfigureAwait(false);
        if (read == 0)
            throw new EndOfStreamException("The driver returned an empty event stream.");
        _pendingEvents = EventParser.Parse(buffer.AsSpan(0, read));
        if (_pendingEvents.Count == 0)
            throw new MonitorException(MonitorErrorKind.ProtocolError, "No event was decoded.");
        var value = _pendingEvents[0];
        _pendingEvents.RemoveAt(0);
        return value;
    }

    public MonitorEvent ReadEvent(CancellationToken cancellationToken = default) =>
        ReadEventAsync(cancellationToken).AsTask().GetAwaiter().GetResult();

    public async IAsyncEnumerable<MonitorEvent> ReadEventsAsync(
        [EnumeratorCancellation] CancellationToken cancellationToken = default)
    {
        while (true)
            yield return await ReadEventAsync(cancellationToken).ConfigureAwait(false);
    }

    private unsafe void ChangePort(string name, bool add)
    {
        ThrowIfDisposed();
        var normalized = NormalizePort(name);
        Span<ushort> input = stackalloc ushort[NativeConstants.PortNameChars];
        for (var index = 0; index < normalized.Length; index++)
            input[index] = normalized[index];
        fixed (ushort* pointer = input)
            Ioctl(
                add ? NativeConstants.IoctlAddPort : NativeConstants.IoctlRemovePort,
                pointer, (uint)(input.Length * 2), null, 0);
    }

    private static string NormalizePort(string name)
    {
        if (name is null)
            throw new ArgumentNullException(nameof(name));
        var value = name.ToUpperInvariant();
        if (!value.StartsWith("COM", StringComparison.Ordinal) ||
            !ushort.TryParse(value.AsSpan(3), out var index) ||
            index is < 1 or > 256 ||
            value != $"COM{index}")
            throw new ArgumentException("Port must be COM1 through COM256.", nameof(name));
        return value;
    }

    private static unsafe DriverVersion QueryVersion(SafeFileHandle handle)
    {
        Span<byte> output = stackalloc byte[12];
        fixed (byte* pointer = output)
        {
            Ioctl(handle, NativeConstants.IoctlGetVersion, null, 0, pointer, 12);
        }
        return new DriverVersion(
            BinaryPrimitives.ReadUInt16LittleEndian(output),
            BinaryPrimitives.ReadUInt16LittleEndian(output[2..]),
            BinaryPrimitives.ReadUInt32LittleEndian(output[4..]),
            BinaryPrimitives.ReadUInt32LittleEndian(output[8..]));
    }

    private unsafe void Ioctl(
        uint code, void* input, uint inputSize, void* output, uint outputSize) =>
        Ioctl(_controlHandle, code, input, inputSize, output, outputSize);

    private static unsafe void Ioctl(
        SafeFileHandle handle,
        uint code,
        void* input,
        uint inputSize,
        void* output,
        uint outputSize)
    {
        if (!NativeMethods.DeviceIoControl(
                handle, code, input, inputSize, output, outputSize, out _, null))
        {
            var error = Marshal.GetLastWin32Error();
            throw new Win32Exception(error);
        }
    }

    private static bool EnsureServiceRunning(TimeSpan timeout)
    {
        using var manager = NativeMethods.OpenSCManager(
            null, null, NativeConstants.ScManagerConnect);
        if (manager.IsInvalid)
            ThrowServiceError("OpenSCManager");
        using (var queryService = NativeMethods.OpenService(
                   manager, ServiceName, NativeConstants.ServiceQueryStatus))
        {
            if (queryService.IsInvalid)
                ThrowServiceError("OpenService");
            if (QueryService(queryService).CurrentState == NativeConstants.ServiceRunning)
                return false;
        }

        using var service = NativeMethods.OpenService(
            manager, ServiceName,
            NativeConstants.ServiceQueryStatus | NativeConstants.ServiceStart);
        if (service.IsInvalid)
            ThrowServiceError("OpenService");

        var status = QueryService(service);
        if (status.CurrentState == NativeConstants.ServiceRunning)
            return false;
        if (status.CurrentState == NativeConstants.ServiceStopped &&
            !NativeMethods.StartService(service, 0, 0))
        {
            var error = Marshal.GetLastWin32Error();
            if (error != NativeConstants.ErrorServiceAlreadyRunning)
                throw ServiceException("StartService", error);
        }

        var deadline = Stopwatch.StartNew();
        while (deadline.Elapsed < timeout)
        {
            Thread.Sleep(100);
            status = QueryService(service);
            if (status.CurrentState == NativeConstants.ServiceRunning)
                return true;
            if (status.CurrentState == NativeConstants.ServiceStopped &&
                status.Win32ExitCode != 0)
                throw ServiceException(
                    $"Driver stopped with error {status.Win32ExitCode}",
                    (int)status.Win32ExitCode);
        }
        throw new MonitorException(
            MonitorErrorKind.ServiceStartFailed, "Timed out waiting for com-monitor to start.");
    }

    private static ServiceStatusProcess QueryService(SafeServiceHandle service)
    {
        if (!NativeMethods.QueryServiceStatusEx(
                service, NativeConstants.ScStatusProcessInfo, out var status,
                (uint)Marshal.SizeOf<ServiceStatusProcess>(), out _))
            ThrowServiceError("QueryServiceStatusEx");
        return status;
    }

    private static void ThrowServiceError(string operation)
    {
        var error = Marshal.GetLastWin32Error();
        throw ServiceException(operation, error);
    }

    private static MonitorException ServiceException(string operation, int error) =>
        new(
            MonitorErrorKind.ServiceStartFailed,
            $"{operation}: {new Win32Exception(error).Message}",
            error);

    private static bool ServiceExists()
    {
        using var manager = NativeMethods.OpenSCManager(
            null, null, NativeConstants.ScManagerConnect);
        if (manager.IsInvalid)
            return false;
        using var service = NativeMethods.OpenService(
            manager, ServiceName, NativeConstants.ServiceQueryStatus);
        return !service.IsInvalid;
    }

    private static bool IsInstallationComplete() =>
        ServiceExists() && IsUpperFilterRegistered();

    private static bool IsUpperFilterRegistered()
    {
        using var key = Registry.LocalMachine.OpenSubKey(ClassKey);
        var filters = key?.GetValue("UpperFilters") as string[];
        return filters?.Contains(ServiceName, StringComparer.OrdinalIgnoreCase) == true;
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

    private static async Task InstallElevatedAsync()
    {
        var directory = ExtractAssets();
        try
        {
            var script = Path.Combine(directory, "install.ps1");
            var package = directory.Replace("'", "''", StringComparison.Ordinal);
            var command =
                $"& '{script.Replace("'", "''", StringComparison.Ordinal)}' " +
                $"-PackageDirectory '{package}'";
            var encoded = Convert.ToBase64String(Encoding.Unicode.GetBytes(command));
            var start = new ProcessStartInfo {
                FileName = "powershell.exe",
                Arguments = $"-NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {encoded}",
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
                throw new MonitorException(
                    MonitorErrorKind.ElevationCancelled,
                    "The UAC elevation request was cancelled.",
                    exception.NativeErrorCode,
                    exception);
            }
            using (process)
            {
                // Once an elevated installation starts it must run to completion; deleting
                // its extracted package on caller cancellation would corrupt installation.
                await process.WaitForExitAsync().ConfigureAwait(false);
                if (process.ExitCode != 0)
                    throw new MonitorException(
                        MonitorErrorKind.InstallFailed,
                        $"Driver installer exited with code {process.ExitCode}.");
            }
        }
        finally
        {
            try { Directory.Delete(directory, recursive: true); }
            catch { /* Best-effort cleanup; elevated process may still hold a file briefly. */ }
        }
    }

    private static string ExtractAssets()
    {
        var assembly = typeof(SerialPortMonitor).Assembly;
        var directory = Path.Combine(
            Path.GetTempPath(), "SerialPort.Monitor",
            Convert.ToHexString(RandomNumberGenerator.GetBytes(12)));
        Directory.CreateDirectory(directory);
        foreach (var file in new[] {
                     "install.ps1", "uninstall.ps1", "restart-ports.ps1",
                     "com_monitor.inf", "com_monitor.sys", "com_monitor.cat" })
        {
            var resource = $"SerialPort.Monitor.DriverAssets.{file}";
            using var input = assembly.GetManifestResourceStream(resource) ??
                throw new MonitorException(
                    MonitorErrorKind.InstallFailed, $"Embedded asset {file} is missing.");
            using var output = File.Create(Path.Combine(directory, file));
            input.CopyTo(output);
        }
        return directory;
    }

    private static async Task<bool> WaitSemaphoreAsync(
        Semaphore semaphore, TimeSpan timeout, CancellationToken cancellationToken)
    {
        return await Task.Run(
            () => semaphore.WaitOne(timeout),
            cancellationToken).ConfigureAwait(false);
    }

    private static void ValidatePlatform()
    {
        if (!OperatingSystem.IsWindows() ||
            RuntimeInformation.ProcessArchitecture != Architecture.X64)
            throw new MonitorException(
                MonitorErrorKind.UnsupportedPlatform,
                "SerialPort.Monitor supports Windows x64 processes only.");
    }

    private void ThrowIfDisposed()
    {
        ObjectDisposedException.ThrowIf(
            Volatile.Read(ref _disposed) != 0, this);
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            _stream.Dispose();
            _controlHandle.Dispose();
        }
    }

    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) == 0)
        {
            await _stream.DisposeAsync().ConfigureAwait(false);
            _controlHandle.Dispose();
        }
    }
}
