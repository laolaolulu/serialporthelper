#include <Windows.h>
#include <stdio.h>
#include <wchar.h>

#include "../../include/com_monitor.h"

static void print_error(const wchar_t *operation)
{
    fwprintf(stderr, L"%ls failed: Win32 error %lu\n", operation, GetLastError());
}

static HANDLE open_monitor(void)
{
    HANDLE handle = CreateFileW(
        L"\\\\.\\com-monitor",
        GENERIC_READ | GENERIC_WRITE,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        NULL,
        OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL,
        NULL);
    if (handle == INVALID_HANDLE_VALUE) {
        print_error(L"CreateFileW(\\\\.\\com-monitor)");
    }
    return handle;
}

static BOOL make_port_name(const wchar_t *text, COM_MONITOR_PORT_NAME *port)
{
    size_t length;

    ZeroMemory(port, sizeof(*port));
    if (wcsncmp(text, L"COM", 3) != 0 && wcsncmp(text, L"com", 3) != 0) {
        fwprintf(stderr, L"port must be COM1..COM256\n");
        return FALSE;
    }
    length = wcslen(text);
    if (length == 0 || length >= COM_MONITOR_PORT_NAME_CHARS) {
        fwprintf(stderr, L"invalid port name\n");
        return FALSE;
    }
    memcpy(port->Name, text, length * sizeof(WCHAR));
    return TRUE;
}

static int change_port(HANDLE handle, const wchar_t *name, BOOL add)
{
    COM_MONITOR_PORT_NAME port;
    DWORD returned = 0;
    DWORD ioctl = add ? COM_MONITOR_IOCTL_ADD_PORT : COM_MONITOR_IOCTL_REMOVE_PORT;

    if (!make_port_name(name, &port)) {
        return 2;
    }
    if (!DeviceIoControl(
            handle, ioctl, &port, sizeof(port), NULL, 0, &returned, NULL)) {
        print_error(add ? L"ADD_PORT" : L"REMOVE_PORT");
        return 1;
    }
    wprintf(L"%ls %ls\n", add ? L"monitoring" : L"removed", name);
    return 0;
}

static int list_ports(HANDLE handle)
{
    COM_MONITOR_PORT_LIST list;
    DWORD returned = 0;
    ULONG index;

    ZeroMemory(&list, sizeof(list));
    if (!DeviceIoControl(
            handle,
            COM_MONITOR_IOCTL_QUERY_PORTS,
            NULL,
            0,
            &list,
            sizeof(list),
            &returned,
            NULL)) {
        print_error(L"QUERY_PORTS");
        return 1;
    }
    wprintf(L"%lu configured port(s)\n", list.Count);
    for (index = 0; index < list.Count && index < COM_MONITOR_MAX_PORTS; ++index) {
        wprintf(
            L"  %-8ls present=%ls monitoring=%ls\n",
            list.Ports[index].Name,
            list.Ports[index].Present ? L"yes" : L"no",
            list.Ports[index].Monitoring ? L"yes" : L"no");
    }
    return 0;
}

static void print_payload(const BYTE *payload, ULONG size)
{
    ULONG index;
    ULONG shown = size < 64 ? size : 64;

    for (index = 0; index < shown; ++index) {
        wprintf(L"%02X ", payload[index]);
    }
    if (shown < size) {
        wprintf(L"...");
    }
}

static int read_events(HANDLE handle)
{
    BYTE buffer[64 * 1024];

    for (;;) {
        DWORD received = 0;
        DWORD offset = 0;

        if (!ReadFile(handle, buffer, sizeof(buffer), &received, NULL)) {
            print_error(L"ReadFile");
            return 1;
        }
        while (offset < received) {
            const COM_MONITOR_EVENT_HEADER *event;
            const BYTE *payload;

            if (received - offset < sizeof(*event)) {
                fwprintf(stderr, L"short event header\n");
                return 1;
            }
            event = (const COM_MONITOR_EVENT_HEADER *)(buffer + offset);
            if (event->Magic != COM_MONITOR_EVENT_MAGIC ||
                event->AbiVersion != COM_MONITOR_ABI_VERSION ||
                event->HeaderSize != sizeof(*event) ||
                event->RecordSize < sizeof(*event) ||
                event->RecordSize > received - offset ||
                event->PayloadSize > event->RecordSize - sizeof(*event)) {
                fwprintf(stderr, L"invalid event frame at offset %lu\n", offset);
                return 1;
            }
            payload = (const BYTE *)event + event->HeaderSize;
            wprintf(
                L"#%llu %-7ls %ls pid=%lu status=0x%08lX bytes=%lu/%lu flags=0x%08lX: ",
                event->Sequence,
                event->PortName,
                event->Direction == COM_MONITOR_DIRECTION_RX ? L"RX" : L"TX",
                event->ProcessId,
                (ULONG)event->Status,
                event->PayloadSize,
                event->OriginalSize,
                event->Flags);
            print_payload(payload, event->PayloadSize);
            wprintf(L"\n");
            offset += event->RecordSize;
        }
    }
}

static void usage(const wchar_t *program)
{
    fwprintf(
        stderr,
        L"Usage:\n"
        L"  %ls add COM1\n"
        L"  %ls remove COM1\n"
        L"  %ls list\n"
        L"  %ls read\n",
        program,
        program,
        program,
        program);
}

int wmain(int argc, wchar_t **argv)
{
    HANDLE handle;
    int result;

    if (argc < 2) {
        usage(argv[0]);
        return 2;
    }
    handle = open_monitor();
    if (handle == INVALID_HANDLE_VALUE) {
        return 1;
    }

    if (_wcsicmp(argv[1], L"add") == 0 && argc == 3) {
        result = change_port(handle, argv[2], TRUE);
    } else if (_wcsicmp(argv[1], L"remove") == 0 && argc == 3) {
        result = change_port(handle, argv[2], FALSE);
    } else if (_wcsicmp(argv[1], L"list") == 0 && argc == 2) {
        result = list_ports(handle);
    } else if (_wcsicmp(argv[1], L"read") == 0 && argc == 2) {
        result = read_events(handle);
    } else {
        usage(argv[0]);
        result = 2;
    }
    CloseHandle(handle);
    return result;
}
