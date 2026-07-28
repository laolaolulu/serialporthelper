#pragma once

#include <stdint.h>
#if defined(_KERNEL_MODE)
#include <ntddk.h>
#else
#include <windows.h>
#include <winioctl.h>
#endif

#ifdef __cplusplus
extern "C" {
#endif

#define COM_VIRTUAL_ABI_VERSION 1u
#define COM_VIRTUAL_FRAME_MAGIC 0x54525643u /* "CVRT" little-endian */
#define COM_VIRTUAL_MAX_PORTS 256u
#define COM_VIRTUAL_MAX_FRAME_PAYLOAD 4096u
#define COM_VIRTUAL_DEVICE_PATH L"\\\\.\\com-virtual"

#define COM_VIRTUAL_FILE_DEVICE 0x8338u
#define COM_VIRTUAL_CTL(function, access) \
    CTL_CODE(COM_VIRTUAL_FILE_DEVICE, (function), METHOD_BUFFERED, (access))

#define COM_VIRTUAL_IOCTL_GET_VERSION \
    COM_VIRTUAL_CTL(0x800, FILE_READ_DATA)
#define COM_VIRTUAL_IOCTL_CLAIM_DATA_CHANNEL \
    COM_VIRTUAL_CTL(0x801, FILE_READ_DATA | FILE_WRITE_DATA)
#define COM_VIRTUAL_IOCTL_ADD_PORT \
    COM_VIRTUAL_CTL(0x802, FILE_WRITE_DATA)
#define COM_VIRTUAL_IOCTL_REMOVE_PORT \
    COM_VIRTUAL_CTL(0x803, FILE_WRITE_DATA)
#define COM_VIRTUAL_IOCTL_QUERY_PORTS \
    COM_VIRTUAL_CTL(0x804, FILE_READ_DATA)

#define COM_VIRTUAL_FRAME_BEGIN    0x00000001u
#define COM_VIRTUAL_FRAME_CONTINUE 0x00000002u
#define COM_VIRTUAL_FRAME_END      0x00000004u

typedef enum COM_VIRTUAL_DIRECTION {
    ComVirtualComToController = 1,
    ComVirtualControllerToCom = 2
} COM_VIRTUAL_DIRECTION;

typedef enum COM_VIRTUAL_PORT_STATE {
    ComVirtualPortEmpty = 0,
    ComVirtualPortCreating = 1,
    ComVirtualPortReady = 2,
    ComVirtualPortRemoving = 3
} COM_VIRTUAL_PORT_STATE;

typedef struct COM_VIRTUAL_VERSION {
    uint16_t AbiVersion;
    uint16_t FrameHeaderSize;
    uint32_t MaxPorts;
    uint32_t MaxFramePayload;
    uint32_t OutboundSlotCount;
    uint32_t PortRxCapacity;
} COM_VIRTUAL_VERSION;

typedef struct COM_VIRTUAL_ADD_PORT_REQUEST {
    uint16_t RequestedPort; /* 0=AUTO, otherwise 1..256 */
    uint16_t Reserved;
} COM_VIRTUAL_ADD_PORT_REQUEST;

typedef struct COM_VIRTUAL_ADD_PORT_RESULT {
    uint16_t AssignedPort;
    uint8_t State;
    uint8_t Reserved;
    uint64_t InstanceId;
} COM_VIRTUAL_ADD_PORT_RESULT;

typedef struct COM_VIRTUAL_REMOVE_PORT_REQUEST {
    uint16_t Port;
    uint16_t Reserved;
} COM_VIRTUAL_REMOVE_PORT_REQUEST;

typedef struct COM_VIRTUAL_PORT_STATUS {
    uint16_t Port;
    uint8_t State;
    uint8_t IsOpen;
    uint32_t RxQueued;
    uint32_t TxQueued;
    uint64_t InstanceId;
} COM_VIRTUAL_PORT_STATUS;

typedef struct COM_VIRTUAL_PORT_LIST {
    uint32_t Count;
    uint32_t Reserved;
    COM_VIRTUAL_PORT_STATUS Ports[COM_VIRTUAL_MAX_PORTS];
} COM_VIRTUAL_PORT_LIST;

typedef struct COM_VIRTUAL_FRAME_HEADER {
    uint32_t Magic;
    uint16_t AbiVersion;
    uint16_t HeaderSize;
    uint32_t RecordSize;
    uint32_t Flags;
    uint64_t Sequence;
    uint64_t WriteId;
    uint16_t Port;
    uint8_t Direction;
    uint8_t Reserved0;
    uint32_t PayloadSize;
} COM_VIRTUAL_FRAME_HEADER;

#if defined(__cplusplus)
static_assert(sizeof(COM_VIRTUAL_VERSION) == 20, "ABI layout mismatch");
static_assert(sizeof(COM_VIRTUAL_ADD_PORT_RESULT) == 16, "ABI layout mismatch");
static_assert(sizeof(COM_VIRTUAL_PORT_STATUS) == 24, "ABI layout mismatch");
static_assert(sizeof(COM_VIRTUAL_PORT_LIST) == 6152, "ABI layout mismatch");
static_assert(sizeof(COM_VIRTUAL_FRAME_HEADER) == 40, "ABI layout mismatch");
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
_Static_assert(sizeof(COM_VIRTUAL_VERSION) == 20, "ABI layout mismatch");
_Static_assert(sizeof(COM_VIRTUAL_ADD_PORT_RESULT) == 16, "ABI layout mismatch");
_Static_assert(sizeof(COM_VIRTUAL_PORT_STATUS) == 24, "ABI layout mismatch");
_Static_assert(sizeof(COM_VIRTUAL_PORT_LIST) == 6152, "ABI layout mismatch");
_Static_assert(sizeof(COM_VIRTUAL_FRAME_HEADER) == 40, "ABI layout mismatch");
#endif

#ifdef __cplusplus
}
#endif
