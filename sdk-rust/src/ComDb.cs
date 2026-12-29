using System;
using System.Runtime.InteropServices;
using Microsoft.Win32;

public static class ComDb {
    const string Path = @"SOFTWARE\laolaolulu.serialport\ComDbClaims";
    const int NewlyClaimed = 65536;
    const int SharingViolation = 32;

    [DllImport("msports.dll"), DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    static extern int ComDBOpen(out IntPtr db);
    [DllImport("msports.dll"), DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    static extern int ComDBClose(IntPtr db);
    [DllImport("msports.dll"), DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    static extern int ComDBClaimPort(IntPtr db, int port, int force, out int forced);
    [DllImport("msports.dll"), DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    static extern int ComDBReleasePort(IntPtr db, int port);

    // Port zero means release all SDK-owned names, never an individual claim.
    public static int Run(int port, bool claim) {
        if (port < (claim ? 1 : 0) || port > 256) return 87;
        IntPtr db;
        int status = ComDBOpen(out db);
        if (status != 0) return status;
        try {
            using (var key = Registry.LocalMachine.CreateSubKey(Path)) {
                if (port != 0) return Update(key, db, port, claim);
                for (int i = 1; i <= 256; i++) {
                    status = Update(key, db, i, false);
                    if (status != 0) return status;
                }
                return 0;
            }
        } finally { ComDBClose(db); }
    }

    // Never force an existing reservation or release an unmarked port.
    static int Update(RegistryKey key, IntPtr db, int port, bool claim) {
        string name = "COM" + port;
        bool owned = Equals(key.GetValue(name), 1);
        if (owned == claim) return 0;
        if (!claim) {
            int result = ComDBReleasePort(db, port);
            if (result == 0) key.DeleteValue(name, false);
            return result;
        }
        int forced;
        int status = ComDBClaimPort(db, port, 0, out forced);
        if (status == SharingViolation) return 0;
        if (status != 0) return status;
        try {
            key.SetValue(name, 1, RegistryValueKind.DWord);
            return NewlyClaimed;
        } catch {
            ComDBReleasePort(db, port);
            throw;
        }
    }
}
