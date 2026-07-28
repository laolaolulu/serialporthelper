# com-virtual ABI v1

控制端使用 `CreateFileW(L"\\\\.\\com-virtual", ...)` 打开控制设备。所有 IOCTL 都是
`METHOD_BUFFERED`，结构体布局以 `include/com_virtual.h` 为准。

## 管理请求

- `COM_VIRTUAL_IOCTL_GET_VERSION`：返回 ABI 版本、帧头大小和容量限制。
- `COM_VIRTUAL_IOCTL_CLAIM_DATA_CHANNEL`：把当前文件句柄声明为唯一数据控制端。其他句柄
  仍可执行管理请求；重复声明返回 sharing violation。
- `COM_VIRTUAL_IOCTL_ADD_PORT`：`RequestedPort=0` 表示 AUTO，否则为 `1..256`。请求在
  Ports 功能驱动完成接口、符号链接和 `SERIALCOMM` 注册前保持挂起，最长 10 秒。
- `COM_VIRTUAL_IOCTL_REMOVE_PORT`：把动态 PDO 标记为 missing；PnP 删除会取消该 COM
  设备的打开句柄和挂起 I/O。
- `COM_VIRTUAL_IOCTL_QUERY_PORTS`：一次返回最多 256 个端口及其状态、打开标志和队列字节数。

## 数据帧

第三方程序向 COMx 写入的数据由数据控制端通过 `ReadFile` 读取。一次读取可以返回一个或
多个连续的、各自按 8 字节对齐的记录。`Sequence` 在本次驱动加载期间全局递增；
一次 COM 写请求的所有分片共享 `WriteId`。单帧 payload 最大为 4096 字节：

- 第一帧设置 `BEGIN`；
- 中间帧设置 `CONTINUE`；
- 最后一帧设置 `END`；
- 单帧消息同时设置 `BEGIN | END`。

向 COMx 注入数据时，控制端使用 `WriteFile` 写入一个完整记录，方向必须是
`ComVirtualControllerToCom`，`RecordSize` 必须等于
`align8(sizeof(COM_VIRTUAL_FRAME_HEADER) + PayloadSize)`，尾部对齐字节应填零。

出站环为 1024 个槽位，每端口 RX FIFO 为 64 KiB。容量不足时请求保持挂起，直到控制端
读取出站帧或 COM 应用读取 RX 数据；驱动不会静默丢弃数据。

## 生命周期和兼容性

端口列表不持久化，驱动重载或 Windows 重启后为空。COM 设备独占打开。v1 保存并回读
波特率、线路、字符、握手、超时、DTR/RTS、Break 和 WaitMask 等状态；CTS、DSR、DCD
默认有效，但不模拟物理波特率、RTS/CTS 或 XON/XOFF 流控。
