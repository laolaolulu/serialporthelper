using Microsoft.Win32.SafeHandles;
using System.ComponentModel;
using System.Runtime.InteropServices;

namespace Laolaolulu.SerialPort;

internal static class NativeConstants
{
    internal const uint ScManagerConnect = 0x0001;
    internal const uint ServiceQueryStatus = 0x0004;
    internal const uint ServiceStart = 0x0010;
    internal const uint ServiceStopped = 1;
    internal const uint ServiceRunning = 4;
    internal const uint ScStatusProcessInfo = 0;
    internal const uint GenericRead = 0x80000000;
    internal const uint GenericWrite = 0x40000000;
    internal const uint FileShareRead = 1;
    internal const uint FileShareWrite = 2;
    internal const uint OpenExisting = 3;
    internal const uint FileFlagOverlapped = 0x40000000;
    internal const int ErrorServiceAlreadyRunning = 1056;
    internal const int ErrorCancelled = 1223;
    internal const int ErrorIoPending = 997;
    internal const int ErrorSharingViolation = 32;
}

internal static class MonitorNative
{
    internal const ushort AbiVersion = 1;
    internal const uint EventMagic = 0x4E4F4D43;
    internal const int EventHeaderSize = 120;
    internal const int PortNameChars = 32;
    internal const int MaxPorts = 256;
    private const uint DeviceType = 0x8337;
    private static uint CtlCode(uint function, uint access) =>
        (DeviceType << 16) | (access << 14) | (function << 2);

    internal static readonly uint IoctlGetVersion = CtlCode(0x800, 1);
    internal static readonly uint IoctlAddPort = CtlCode(0x801, 2);
    internal static readonly uint IoctlRemovePort = CtlCode(0x802, 2);
    internal static readonly uint IoctlQueryPorts = CtlCode(0x803, 1);
}

internal static class VirtualNative
{
    internal const ushort AbiVersion = 1;
    internal const uint FrameMagic = 0x54525643;
    internal const int FrameHeaderSize = 40;
    internal const int MaxPorts = 256;
    private const uint DeviceType = 0x8338;
    private static uint CtlCode(uint function, uint access) =>
        (DeviceType << 16) | (access << 14) | (function << 2);

    internal static readonly uint IoctlGetVersion = CtlCode(0x800, 1);
    internal static readonly uint IoctlClaimDataChannel = CtlCode(0x801, 3);
    internal static readonly uint IoctlAddPort = CtlCode(0x802, 2);
    internal static readonly uint IoctlRemovePort = CtlCode(0x803, 2);
    internal static readonly uint IoctlQueryPorts = CtlCode(0x804, 1);

    internal static int Align8(int value) => (value + 7) & ~7;
}

[StructLayout(LayoutKind.Sequential)]
internal struct ServiceStatusProcess
{
    public uint ServiceType;
    public uint CurrentState;
    public uint ControlsAccepted;
    public uint Win32ExitCode;
    public uint ServiceSpecificExitCode;
    public uint CheckPoint;
    public uint WaitHint;
    public uint ProcessId;
    public uint ServiceFlags;
}

[StructLayout(LayoutKind.Sequential)]
internal struct NativeOverlapped
{
    public nuint Internal;
    public nuint InternalHigh;
    public uint Offset;
    public uint OffsetHigh;
    public nint EventHandle;
}

[StructLayout(LayoutKind.Sequential)]
internal struct CodeIntegrityInformation
{
    public uint Length;
    public uint Options;
}

internal sealed class SafeServiceHandle : SafeHandleZeroOrMinusOneIsInvalid
{
    private SafeServiceHandle() : base(true) { }
    protected override bool ReleaseHandle() => NativeMethods.CloseServiceHandle(handle);
}

internal static partial class NativeMethods
{
    [DllImport("cfgmgr32.dll", EntryPoint = "CMP_WaitNoPendingInstallEvents")]
    internal static extern uint CM_WaitNoPendingInstallEvents(uint timeoutMilliseconds);

    [DllImport("msports.dll")]
    internal static extern int ComDBOpen(out nint database);

    [DllImport("msports.dll")]
    internal static extern int ComDBClose(nint database);

    [DllImport("msports.dll")]
    internal static extern int ComDBClaimPort(
        nint database,
        uint port,
        [MarshalAs(UnmanagedType.Bool)] bool forceClaim,
        [MarshalAs(UnmanagedType.Bool)] out bool forced);

    [DllImport("msports.dll")]
    internal static extern int ComDBReleasePort(nint database, uint port);

    [DllImport("advapi32.dll", EntryPoint = "OpenSCManagerW", SetLastError = true,
        CharSet = CharSet.Unicode)]
    internal static extern SafeServiceHandle OpenSCManager(
        string? machineName, string? databaseName, uint desiredAccess);

    [DllImport("advapi32.dll", EntryPoint = "OpenServiceW", SetLastError = true,
        CharSet = CharSet.Unicode)]
    internal static extern SafeServiceHandle OpenService(
        SafeServiceHandle manager, string serviceName, uint desiredAccess);

    [LibraryImport("advapi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool QueryServiceStatusEx(
        SafeServiceHandle service, uint infoLevel, out ServiceStatusProcess status,
        uint bufferSize, out uint bytesNeeded);

    [LibraryImport("advapi32.dll", EntryPoint = "StartServiceW", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool StartService(
        SafeServiceHandle service, uint argumentCount, nint arguments);

    [LibraryImport("advapi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool CloseServiceHandle(nint service);

    [LibraryImport("kernel32.dll", EntryPoint = "CreateFileW", SetLastError = true,
        StringMarshalling = StringMarshalling.Utf16)]
    internal static partial SafeFileHandle CreateFile(
        string fileName, uint desiredAccess, uint shareMode, nint securityAttributes,
        uint creationDisposition, uint flagsAndAttributes, nint templateFile);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static unsafe partial bool DeviceIoControl(
        SafeFileHandle device, uint controlCode, void* input, uint inputSize,
        void* output, uint outputSize, out uint returned, NativeOverlapped* overlapped);

    [LibraryImport("kernel32.dll", EntryPoint = "CreateEventW", SetLastError = true)]
    internal static partial nint CreateEvent(
        nint attributes,
        [MarshalAs(UnmanagedType.Bool)] bool manualReset,
        [MarshalAs(UnmanagedType.Bool)] bool initialState,
        nint name);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static unsafe partial bool GetOverlappedResult(
        SafeFileHandle file, NativeOverlapped* overlapped, out uint transferred,
        [MarshalAs(UnmanagedType.Bool)] bool wait);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool CloseHandle(nint handle);

    [LibraryImport("ntdll.dll")]
    internal static partial int NtQuerySystemInformation(
        int informationClass, ref CodeIntegrityInformation information,
        uint informationLength, nint returnLength);
}

internal static class NativeIo
{
    internal static unsafe uint Ioctl(
        SafeFileHandle handle,
        uint code,
        ReadOnlySpan<byte> input,
        Span<byte> output,
        bool overlapped = false)
    {
        fixed (byte* inputPointer = input)
        fixed (byte* outputPointer = output)
        {
            NativeOverlapped nativeOverlapped = default;
            nint eventHandle = 0;
            try
            {
                NativeOverlapped* pointer = null;
                if (overlapped)
                {
                    eventHandle = NativeMethods.CreateEvent(0, true, false, 0);
                    if (eventHandle == 0)
                        ThrowNative("CreateEvent");
                    nativeOverlapped.EventHandle = eventHandle;
                    pointer = &nativeOverlapped;
                }

                var success = NativeMethods.DeviceIoControl(
                    handle,
                    code,
                    input.IsEmpty ? null : inputPointer,
                    (uint)input.Length,
                    output.IsEmpty ? null : outputPointer,
                    (uint)output.Length,
                    out var returned,
                    pointer);
                if (success)
                    return returned;

                var error = Marshal.GetLastWin32Error();
                if (overlapped && error == NativeConstants.ErrorIoPending)
                {
                    if (!NativeMethods.GetOverlappedResult(
                            handle, pointer, out returned, true))
                        ThrowNative("GetOverlappedResult");
                    return returned;
                }
                throw MapWin32("DeviceIoControl", error);
            }
            finally
            {
                if (eventHandle != 0)
                    NativeMethods.CloseHandle(eventHandle);
            }
        }
    }

    internal static SerialPortHelperException MapWin32(string operation, int error) =>
        new(
            error == NativeConstants.ErrorSharingViolation
                ? SerialPortHelperErrorKind.DataChannelInUse
                : SerialPortHelperErrorKind.NativeError,
            $"{operation}: {new Win32Exception(error).Message}",
            error);

    private static void ThrowNative(string operation)
    {
        var error = Marshal.GetLastWin32Error();
        throw MapWin32(operation, error);
    }
}
