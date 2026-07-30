// 文件职责：集中声明 C# SDK 使用的 Win32、配置管理器和设备控制原生接口。

using Microsoft.Win32.SafeHandles;
using System.ComponentModel;
using System.Runtime.InteropServices;

namespace Laolaolulu.SerialPort;

// 类型 NativeConstants：集中表达该模块的相关数据和操作。
internal static class NativeConstants
{
    // 字段 ScManagerConnect：保存当前处理步骤所需的中间值。
    internal const uint ScManagerConnect = 0x0001;
    // 字段 ServiceQueryStatus：保存操作返回的状态码或结果。
    internal const uint ServiceQueryStatus = 0x0004;
    // 字段 ServiceStart：保存当前处理步骤所需的中间值。
    internal const uint ServiceStart = 0x0010;
    // 字段 ServiceStopped：保存当前处理步骤所需的中间值。
    internal const uint ServiceStopped = 1;
    // 字段 ServiceRunning：保存当前处理步骤所需的中间值。
    internal const uint ServiceRunning = 4;
    // 字段 ScStatusProcessInfo：保存当前处理步骤所需的中间值。
    internal const uint ScStatusProcessInfo = 0;
    // 字段 GenericRead：保存当前处理步骤所需的中间值。
    internal const uint GenericRead = 0x80000000;
    // 字段 GenericWrite：保存当前处理步骤所需的中间值。
    internal const uint GenericWrite = 0x40000000;
    // 字段 FileShareRead：保存当前处理步骤所需的中间值。
    internal const uint FileShareRead = 1;
    // 字段 FileShareWrite：保存当前处理步骤所需的中间值。
    internal const uint FileShareWrite = 2;
    // 字段 OpenExisting：保存当前处理步骤所需的中间值。
    internal const uint OpenExisting = 3;
    // 字段 FileFlagOverlapped：保存当前处理步骤所需的中间值。
    internal const uint FileFlagOverlapped = 0x40000000;
    // 字段 ErrorServiceAlreadyRunning：保存当前处理步骤所需的中间值。
    internal const int ErrorServiceAlreadyRunning = 1056;
    // 字段 ErrorCancelled：保存当前处理步骤所需的中间值。
    internal const int ErrorCancelled = 1223;
    // 字段 ErrorIoPending：记录对应条件或生命周期状态。
    internal const int ErrorIoPending = 997;
    // 字段 ErrorSharingViolation：保存当前处理步骤所需的中间值。
    internal const int ErrorSharingViolation = 32;
}

// 类型 MonitorNative：集中表达该模块的相关数据和操作。
internal static class MonitorNative
{
    // 字段 EventMagic：保存当前处理步骤所需的中间值。
    internal const uint EventMagic = 0x4E4F4D43;
    // 字段 EventHeaderSize：保存长度、数量或容量限制。
    internal const int EventHeaderSize = 112;
    // 字段 PortNameChars：保存当前处理步骤所需的中间值。
    internal const int PortNameChars = 32;
    // 字段 MaxPorts：保存当前处理步骤所需的中间值。
    internal const int MaxPorts = 256;
    // 字段 DeviceType：保存当前处理步骤所需的中间值。
    private const uint DeviceType = 0x8337;
    // 方法 CtlCode：封装对应处理步骤，并集中管理其状态与错误边界。
    private static uint CtlCode(uint function, uint access) =>
        (DeviceType << 16) | (access << 14) | (function << 2);

    // 字段 IoctlAddPort：保存当前对象的编号、位置或唯一标识。
    internal static readonly uint IoctlAddPort = CtlCode(0x800, 2);
    // 字段 IoctlRemovePort：保存当前对象的编号、位置或唯一标识。
    internal static readonly uint IoctlRemovePort = CtlCode(0x801, 2);
    // 字段 IoctlQueryPorts：保存当前处理步骤所需的中间值。
    internal static readonly uint IoctlQueryPorts = CtlCode(0x802, 1);
}

// 类型 VirtualNative：集中表达该模块的相关数据和操作。
internal static class VirtualNative
{
    // 字段 FrameMagic：保存当前处理步骤所需的中间值。
    internal const uint FrameMagic = 0x54525643;
    // 字段 FrameHeaderSize：保存长度、数量或容量限制。
    internal const int FrameHeaderSize = 40;
    // 字段 MaxPorts：保存当前处理步骤所需的中间值。
    internal const int MaxPorts = 256;
    // 字段 MaxFramePayload：保存当前处理的二进制数据或缓冲区。
    internal const int MaxFramePayload = 4096;
    // 字段 OutboundSlotCount：保存长度、数量或容量限制。
    internal const int OutboundSlotCount = 1024;
    // 字段 DeviceType：保存当前处理步骤所需的中间值。
    private const uint DeviceType = 0x8338;
    // 方法 CtlCode：封装对应处理步骤，并集中管理其状态与错误边界。
    private static uint CtlCode(uint function, uint access) =>
        (DeviceType << 16) | (access << 14) | (function << 2);

    // 字段 IoctlClaimDataChannel：保存当前处理步骤所需的中间值。
    internal static readonly uint IoctlClaimDataChannel = CtlCode(0x800, 3);
    // 字段 IoctlAddPort：保存当前对象的编号、位置或唯一标识。
    internal static readonly uint IoctlAddPort = CtlCode(0x801, 2);
    // 字段 IoctlRemovePort：保存当前对象的编号、位置或唯一标识。
    internal static readonly uint IoctlRemovePort = CtlCode(0x802, 2);
    // 字段 IoctlQueryPorts：保存当前处理步骤所需的中间值。
    internal static readonly uint IoctlQueryPorts = CtlCode(0x803, 1);

    // 方法 Align8：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static int Align8(int value) => (value + 7) & ~7;
}

[StructLayout(LayoutKind.Sequential)]
// 类型 ServiceStatusProcess：集中表达该模块的相关数据和操作。
internal struct ServiceStatusProcess
{
    // 字段 ServiceType：保存当前处理步骤所需的中间值。
    public uint ServiceType;
    // 字段 CurrentState：保存当前请求、上下文或配置状态。
    public uint CurrentState;
    // 字段 ControlsAccepted：保存当前处理步骤所需的中间值。
    public uint ControlsAccepted;
    // 字段 Win32ExitCode：保存操作返回的状态码或结果。
    public uint Win32ExitCode;
    // 字段 ServiceSpecificExitCode：保存操作返回的状态码或结果。
    public uint ServiceSpecificExitCode;
    // 字段 CheckPoint：保存当前处理步骤所需的中间值。
    public uint CheckPoint;
    // 字段 WaitHint：保存当前处理步骤所需的中间值。
    public uint WaitHint;
    // 字段 ProcessId：保存当前对象的编号、位置或唯一标识。
    public uint ProcessId;
    // 字段 ServiceFlags：保存当前处理步骤所需的中间值。
    public uint ServiceFlags;
}

[StructLayout(LayoutKind.Sequential)]
// 类型 NativeOverlapped：集中表达该模块的相关数据和操作。
internal struct NativeOverlapped
{
    // 字段 Internal：保存当前处理步骤所需的中间值。
    public nuint Internal;
    // 字段 InternalHigh：保存当前处理步骤所需的中间值。
    public nuint InternalHigh;
    // 字段 Offset：保存当前对象的编号、位置或唯一标识。
    public uint Offset;
    // 字段 OffsetHigh：保存当前处理步骤所需的中间值。
    public uint OffsetHigh;
    // 字段 EventHandle：保存对应的系统资源或同步对象句柄。
    public nint EventHandle;
}

[StructLayout(LayoutKind.Sequential)]
// 类型 CodeIntegrityInformation：集中表达该模块的相关数据和操作。
internal struct CodeIntegrityInformation
{
    // 字段 Length：保存长度、数量或容量限制。
    public uint Length;
    // 字段 Options：保存当前请求、上下文或配置状态。
    public uint Options;
}

// 类型 SafeServiceHandle：集中表达该模块的相关数据和操作。
internal sealed class SafeServiceHandle : SafeHandleZeroOrMinusOneIsInvalid
{
    // 方法 SafeServiceHandle：封装对应处理步骤，并集中管理其状态与错误边界。
    private SafeServiceHandle() : base(true) { }
    // 方法 ReleaseHandle：释放持有的句柄、内存或同步资源。
    protected override bool ReleaseHandle() => NativeMethods.CloseServiceHandle(handle);
}

// 类型 NativeMethods：集中表达该模块的相关数据和操作。
internal static partial class NativeMethods
{
    [DllImport("cfgmgr32.dll", EntryPoint = "CMP_WaitNoPendingInstallEvents")]
    // 方法 CM_WaitNoPendingInstallEvents：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static extern uint CM_WaitNoPendingInstallEvents(uint timeoutMilliseconds);

    [DllImport("msports.dll")]
    // 方法 ComDBOpen：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static extern int ComDBOpen(out nint database);

    [DllImport("msports.dll")]
    // 方法 ComDBClose：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static extern int ComDBClose(nint database);

    [DllImport("msports.dll")]
    // 方法 ComDBClaimPort：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static extern int ComDBClaimPort(
        nint database,
        uint port,
        [MarshalAs(UnmanagedType.Bool)] bool forceClaim,
        [MarshalAs(UnmanagedType.Bool)] out bool forced);

    [DllImport("msports.dll")]
    // 方法 ComDBReleasePort：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static extern int ComDBReleasePort(nint database, uint port);

    [DllImport("advapi32.dll", EntryPoint = "OpenSCManagerW", SetLastError = true,
        CharSet = CharSet.Unicode)]
    // 方法 OpenSCManager：打开对应设备或系统资源并返回受管句柄。
    internal static extern SafeServiceHandle OpenSCManager(
        string? machineName, string? databaseName, uint desiredAccess);

    [DllImport("advapi32.dll", EntryPoint = "OpenServiceW", SetLastError = true,
        CharSet = CharSet.Unicode)]
    // 方法 OpenService：打开对应设备或系统资源并返回受管句柄。
    internal static extern SafeServiceHandle OpenService(
        SafeServiceHandle manager, string serviceName, uint desiredAccess);

    [LibraryImport("advapi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    // 方法 QueryServiceStatusEx：查询并返回对应状态或标识值。
    internal static partial bool QueryServiceStatusEx(
        SafeServiceHandle service, uint infoLevel, out ServiceStatusProcess status,
        uint bufferSize, out uint bytesNeeded);

    [LibraryImport("advapi32.dll", EntryPoint = "StartServiceW", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    // 方法 StartService：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static partial bool StartService(
        SafeServiceHandle service, uint argumentCount, nint arguments);

    [LibraryImport("advapi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    // 方法 CloseServiceHandle：释放持有的句柄、内存或同步资源。
    internal static partial bool CloseServiceHandle(nint service);

    [LibraryImport("kernel32.dll", EntryPoint = "CreateFileW", SetLastError = true,
        StringMarshalling = StringMarshalling.Utf16)]
    // 方法 CreateFile：创建并配置对应对象或设备资源。
    internal static partial SafeFileHandle CreateFile(
        string fileName, uint desiredAccess, uint shareMode, nint securityAttributes,
        uint creationDisposition, uint flagsAndAttributes, nint templateFile);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    // 方法 DeviceIoControl：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static unsafe partial bool DeviceIoControl(
        SafeFileHandle device, uint controlCode, void* input, uint inputSize,
        void* output, uint outputSize, out uint returned, NativeOverlapped* overlapped);

    [LibraryImport("kernel32.dll", EntryPoint = "CreateEventW", SetLastError = true)]
    // 方法 CreateEvent：创建并配置对应对象或设备资源。
    internal static partial nint CreateEvent(
        nint attributes,
        [MarshalAs(UnmanagedType.Bool)] bool manualReset,
        [MarshalAs(UnmanagedType.Bool)] bool initialState,
        nint name);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    // 方法 GetOverlappedResult：查询并返回对应状态或标识值。
    internal static unsafe partial bool GetOverlappedResult(
        SafeFileHandle file, NativeOverlapped* overlapped, out uint transferred,
        [MarshalAs(UnmanagedType.Bool)] bool wait);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    // 方法 CloseHandle：释放持有的句柄、内存或同步资源。
    internal static partial bool CloseHandle(nint handle);

    [LibraryImport("ntdll.dll")]
    // 方法 NtQuerySystemInformation：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static partial int NtQuerySystemInformation(
        int informationClass, ref CodeIntegrityInformation information,
        uint informationLength, nint returnLength);
}

// 类型 NativeIo：集中表达该模块的相关数据和操作。
internal static class NativeIo
{
    // 方法 Ioctl：封装对应处理步骤，并集中管理其状态与错误边界。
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

                // 局部变量 success：保存当前处理步骤所需的中间值。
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

                // 局部变量 error：保存操作返回的状态码或结果。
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

    // 方法 MapWin32：封装对应处理步骤，并集中管理其状态与错误边界。
    internal static SerialPortHelperException MapWin32(string operation, int error) =>
        new(
            error == NativeConstants.ErrorSharingViolation
                ? SerialPortHelperErrorKind.DataChannelInUse
                : SerialPortHelperErrorKind.NativeError,
            $"{operation}: {new Win32Exception(error).Message}",
            error);

    // 方法 ThrowNative：封装对应处理步骤，并集中管理其状态与错误边界。
    private static void ThrowNative(string operation)
    {
        // 局部变量 error：保存操作返回的状态码或结果。
        var error = Marshal.GetLastWin32Error();
        throw MapWin32(operation, error);
    }
}
