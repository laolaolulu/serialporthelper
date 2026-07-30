// 文件职责：管理 Windows COM Name Arbiter 中的端口占用，并记录由本套件持有的占用。

using Microsoft.Win32;
using System.ComponentModel;
using System.Runtime.InteropServices;

namespace Laolaolulu.SerialPort;

// 类型 ComPortDatabase：集中表达该模块的相关数据和操作。
internal static class ComPortDatabase
{
    // 字段 ErrorSuccess：保存当前处理步骤所需的中间值。
    private const int ErrorSuccess = 0;
    // 字段 ErrorSharingViolation：保存当前处理步骤所需的中间值。
    private const int ErrorSharingViolation = 32;
    // 字段 ClaimsKey：保存名称、路径或文本配置值。
    private const string ClaimsKey =
        @"SOFTWARE\laolaolulu.serialport\ComDbClaims";

    // 方法 Claim：获取资源所有权并防止并发冲突。
    internal static ClaimResult Claim(ushort port)
    {
        if (IsOwned(port))
            return ClaimResult.PreviouslyOwned;

        // 局部变量 status：保存操作返回的状态码或结果。
        var status = NativeMethods.ComDBOpen(out var database);
        if (status != ErrorSuccess)
            Throw("ComDBOpen", status);
        try
        {
            status = NativeMethods.ComDBClaimPort(
                database, port, false, out _);
            if (status == ErrorSharingViolation)
                return ClaimResult.AlreadyClaimed;
            if (status != ErrorSuccess)
                Throw($"ComDBClaimPort(COM{port})", status);
            return ClaimResult.NewlyClaimed;
        }
        finally
        {
            NativeMethods.ComDBClose(database);
        }
    }

    // 方法 MarkOwned：更新对应配置或运行状态。
    internal static void MarkOwned(ushort port)
    {
        // 局部变量 key：保存名称、路径或文本配置值。
        using var key = Registry.LocalMachine.CreateSubKey(
            ClaimsKey, writable: true);
        if (key is null)
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.NativeError,
                "Could not persist the COM port database claim.");
        key.SetValue($"COM{port}", 1, RegistryValueKind.DWord);
    }

    // 方法 RollBackNewClaim：回滚未完成操作产生的部分状态。
    internal static void RollBackNewClaim(ushort port)
    {
        Release(port);
        RemoveOwnedMarker(port);
    }

    // 方法 ReleaseIfOwned：释放持有的句柄、内存或同步资源。
    internal static void ReleaseIfOwned(ushort port)
    {
        if (!IsOwned(port))
            return;
        Release(port);
        RemoveOwnedMarker(port);
    }

    // 方法 IsOwned：检查输入或当前状态是否满足约束。
    private static bool IsOwned(ushort port)
    {
        // 局部变量 key：保存名称、路径或文本配置值。
        using var key = Registry.LocalMachine.OpenSubKey(ClaimsKey);
        return key?.GetValue($"COM{port}") is int value && value != 0;
    }

    // 方法 Release：释放持有的句柄、内存或同步资源。
    private static void Release(ushort port)
    {
        // 局部变量 status：保存操作返回的状态码或结果。
        var status = NativeMethods.ComDBOpen(out var database);
        if (status != ErrorSuccess)
            Throw("ComDBOpen", status);
        try
        {
            status = NativeMethods.ComDBReleasePort(database, port);
            if (status != ErrorSuccess)
                Throw($"ComDBReleasePort(COM{port})", status);
        }
        finally
        {
            NativeMethods.ComDBClose(database);
        }
    }

    // 方法 RemoveOwnedMarker：移除指定对象并清理关联状态。
    private static void RemoveOwnedMarker(ushort port)
    {
        // 局部变量 key：保存名称、路径或文本配置值。
        using var key = Registry.LocalMachine.OpenSubKey(
            ClaimsKey, writable: true);
        key?.DeleteValue($"COM{port}", throwOnMissingValue: false);
    }

    // 方法 Throw：封装对应处理步骤，并集中管理其状态与错误边界。
    private static void Throw(string operation, int error) =>
        throw new SerialPortHelperException(
            SerialPortHelperErrorKind.NativeError,
            $"{operation}: {new Win32Exception(error).Message}",
            error);
}

// 类型 ClaimResult：集中表达该模块的相关数据和操作。
internal enum ClaimResult
{
    AlreadyClaimed,
    PreviouslyOwned,
    NewlyClaimed,
}
