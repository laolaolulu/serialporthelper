// 管理 Windows COM Name Arbiter 中的端口占用，并记录由本套件持有的占用。

using Microsoft.Win32;
using System.ComponentModel;

namespace Laolaolulu.SerialPort;

internal static class ComPortDatabase
{
    private const int ErrorSuccess = 0;
    private const int ErrorSharingViolation = 32;
    private const string ClaimsKey =
        @"SOFTWARE\laolaolulu.serialport\ComDbClaims";

    internal static ClaimResult Claim(ushort port)
    {
        if (IsOwned(port))
            return ClaimResult.PreviouslyOwned;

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

    internal static void MarkOwned(ushort port)
    {
        using var key = Registry.LocalMachine.CreateSubKey(
            ClaimsKey, writable: true);
        if (key is null)
            throw new SerialPortHelperException(
                SerialPortHelperErrorKind.NativeError,
                "Could not persist the COM port database claim.");
        key.SetValue($"COM{port}", 1, RegistryValueKind.DWord);
    }

    internal static void RollBackNewClaim(ushort port)
    {
        Release(port);
        RemoveOwnedMarker(port);
    }

    internal static void ReleaseIfOwned(ushort port)
    {
        if (!IsOwned(port))
            return;
        Release(port);
        RemoveOwnedMarker(port);
    }

    internal static void ReleaseAllOwned()
    {
        using var key = Registry.LocalMachine.OpenSubKey(
            ClaimsKey, writable: true);
        if (key is null)
            return;
        foreach (var valueName in key.GetValueNames())
        {
            if (valueName.Length <= 3 ||
                !valueName.StartsWith("COM", StringComparison.OrdinalIgnoreCase) ||
                !ushort.TryParse(valueName.AsSpan(3), out var port) ||
                port is < 1 or > 256)
                continue;
            if (key.GetValue(valueName) is not int flag || flag == 0)
                continue;
            Release(port);
            key.DeleteValue(valueName, throwOnMissingValue: false);
        }
    }

    private static bool IsOwned(ushort port)
    {
        using var key = Registry.LocalMachine.OpenSubKey(ClaimsKey);
        return key?.GetValue($"COM{port}") is int value && value != 0;
    }

    private static void Release(ushort port)
    {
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

    private static void RemoveOwnedMarker(ushort port)
    {
        using var key = Registry.LocalMachine.OpenSubKey(
            ClaimsKey, writable: true);
        key?.DeleteValue($"COM{port}", throwOnMissingValue: false);
    }

    private static void Throw(string operation, int error) =>
        throw new SerialPortHelperException(
            SerialPortHelperErrorKind.NativeError,
            $"{operation}: {new Win32Exception(error).Message}",
            error);
}

internal enum ClaimResult
{
    AlreadyClaimed,
    PreviouslyOwned,
    NewlyClaimed,
}
