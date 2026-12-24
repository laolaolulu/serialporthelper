# laolaolulu.serialport drivers

本目录是 laolaolulu.serialport 的统一 Rust/KMDF 驱动 workspace，包含两个
Windows 10 1903+ x64 驱动：

- `com-tool`：Ports 类全局 Upper Filter、根枚举虚拟串口总线、端口管理和
  两套 Win32 控制设备；
- `com-virtual`：虚拟串口的 Ports 类功能驱动。

`com-monitor` 和 `com-abi` 是静态链接到驱动的内部库，不生成
`.sys`。
所有驱动使用 KMDF 1.25，`windows-drivers-rs` 固定在发布标签 `wdk-v0.5.0`
（提交 `0452304`，包含 `wdk 0.5.0`、`wdk-panic 0.5.0`、`wdk-sys 0.5.2`、`wdk-build 0.6.0`）。

## 目录

```text
.
├── .cargo\config.toml          # x64 MSVC 构建目标配置
├── monitor                     # com-tool 的串口监控核心
├── abi                         # monitor 与虚拟串口共享 ABI
├── support                     # 驱动共享的 KMDF 安全封装
├── tool                        # 生成 com_tool.sys
├── virtual                     # 生成 com_virtual.sys
├── com_tool.inx                # com-tool 驱动安装模板
├── com_virtual.inx             # com-virtual 驱动安装模板
├── build.ps1                   # 检查、构建和打包入口
├── sign-test.ps1               # 测试签名入口
├── wdk-tools.ps1               # 两个入口共享的 WDK 工具查找和执行检查
├── Cargo.toml                  # Rust workspace 配置
├── Cargo.lock                  # 锁定的 Rust 依赖
├── Makefile.toml               # cargo-make 任务
└── README.md
```

## 构建与打包

本地构建需要 Rust MSVC、`x86_64-pc-windows-msvc` 目标、LLVM、Visual Studio Build Tools 和版本匹配的 Windows SDK 与 WDK。若尚未安装 `cargo-make`，先运行 `cargo install cargo-make`。

### 编译并测试签名

在项目根目录打开 PowerShell。日常修改后只需运行一次 `sign-test`，它会自动构建两个驱动、打包、测试签名，并默认调用 `installer\prepare-sdk-assets.ps1` 将产物同步到两套 SDK 资源目录（传 `-SkipSyncSdkAssets` 可跳过同步）。

```powershell
Set-Location .\driver
cargo make sign-test
```

如需清除旧的编译缓存后完整重建，在 `driver\` 目录执行以下命令。

```powershell
cargo clean
cargo make sign-test
```

| 在 `driver\` 目录执行的命令 | 用途 |
| --- | --- |
| `cargo make driver-check` | 检查代码，不生成驱动包 |
| `cargo make driver-package` | 编译并生成未签名的驱动包 |
| `cargo make sign-test` | 编译、测试签名并同步产物到两套 SDK |

如果出现 `libclang.dll was not found`，请确认已安装 LLVM。若安装在自定义位置，将下方路径改为包含 `libclang.dll` 的目录，再在同一 PowerShell 窗口重试。

```powershell
$env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin'
Test-Path "$env:LIBCLANG_PATH\libclang.dll"
```

### GitHub Release 构建

GitHub Release 使用 NuGet 提供的 WDK/SDK，在 driver 目录执行与本地相同的双驱动测试签名脚本。

```powershell
.\sign-test.ps1
```

构建流程保持为四步：Cargo 编译两个驱动、复制并改名为 `.sys`、使用 StampInf/InfVerif
处理 INF、使用 Inf2Cat 生成未签名 CAT。`driver-check` 只执行第一步，不修改安装包。
`sign-test` 自动准备测试证书，依次签署 SYS、生成 CAT 并签署 CAT。

### 本地构建产物

构建脚本从 `driver\` 下的两个 `.inx` 生成并验证 INF。驱动包输出到项目根目录下的 `installer\`，即从当前目录访问的 `..\installer\`。构建不会自动替换系统中已安装的驱动。

主要输出文件：

```text
installer
├── com_tool.sys
├── com_tool.inf
├── com_tool.cat
├── com_virtual.sys
├── com_virtual.inf
├── com_virtual.cat
└── WDRLocalTestCert.cer
```

## 测试签名

`sign-test.ps1` 与 `windows-drivers-rs` 使用相同的自动测试证书约定：

- 在当前用户的 `WDRTestCertStore` 中查找 `WDRLocalTestCert`；
- 已存在时直接复用，不存在时由 WDK `makecert` 自动创建；
- 把公共证书导出为 `..\installer\WDRLocalTestCert.cer`；
- 先签署两个 SYS，再生成并签署两个 CAT，保证目录记录的是最终 SYS 哈希。

整个过程不需要 PFX、密码或 thumbprint 参数。测试机仍须信任导出的公共证书并以
Test Signing 模式启动。自动生成证书不等于自动信任证书。

## 安装与卸载

在项目根目录使用管理员 PowerShell：

```powershell
.\installer\install.ps1
.\installer\uninstall.ps1
```

统一安装器会验证两个 CAT 使用同一签名者，并只导入匹配的公共 `.cer` 到本机
Root 和 TrustedPublisher，不复制或导入测试证书私钥。

## Win32 API 使用说明

驱动向用户态公开两个控制设备：

| 功能 | Win32 设备路径 | 用途 |
|---|---|---|
| 串口监控 | `\\.\com-monitor` | 配置监控名单并读取串口 TX/RX 事件。 |
| 虚拟串口控制 | `\\.\com-virtual` | 创建、查询、删除虚拟串口以及收发虚拟串口数据。 |

用户态程序通过标准 Windows I/O API 使用这两个设备：

```text
CreateFileW
    │
    ├── DeviceIoControl：发送驱动管理命令
    ├── ReadFile：读取驱动返回的数据
    ├── WriteFile：向虚拟串口注入数据
    ├── CancelIoEx：取消挂起的 I/O
    └── CloseHandle：释放设备句柄
```

本节只介绍 Win32 API 的使用方法，不定义额外的 C SDK。驱动实现的 ABI 以
`abi\src\monitor.rs` 和 `abi\src\virtual_port.rs` 为准。

### CreateFileW

`CreateFileW` 用于打开驱动创建的设备对象，成功后得到一个 Win32 `HANDLE`。后续的
`DeviceIoControl`、`ReadFile`、`WriteFile` 和 `CancelIoEx` 都使用这个句柄。

#### lpFileName

指定要打开的设备路径：

| 路径 | 说明 |
|---|---|
| `\\.\com-monitor` | 打开串口监控控制设备。 |
| `\\.\com-virtual` | 打开虚拟串口管理或数据控制设备。 |

#### dwDesiredAccess

表示调用方需要的访问权限：

- `GENERIC_READ`：允许通过句柄读取数据，或调用要求读取权限的 IOCTL。
- `GENERIC_WRITE`：允许通过句柄写入数据，或调用要求写入权限的 IOCTL。
- 控制设备建议使用 `GENERIC_READ | GENERIC_WRITE`，避免后续 IOCTL 因句柄权限不足失败。

这里的“读权限”和“写权限”描述的是当前控制句柄能力，不代表串口数据的最终方向。
例如，对 `com-virtual` 控制句柄执行 `WriteFile`，实际含义是向目标虚拟 COM 的接收队列
注入数据。

#### dwShareMode

控制设备建议允许 `FILE_SHARE_READ | FILE_SHARE_WRITE`：

- 多个进程可以同时打开管理句柄。
- monitor 的每个句柄拥有独立的事件读取游标。
- virtual 管理句柄可以有多个，但数据通道仍然只能由一个句柄声明。

#### lpSecurityAttributes

通常传 `NULL`，表示使用默认安全属性并且不允许子进程继承句柄。

只有确实需要把句柄继承给子进程时，才提供自定义 `SECURITY_ATTRIBUTES`，并把
`bInheritHandle` 设置为真。

#### dwCreationDisposition

设备对象必须使用 `OPEN_EXISTING`。设备已经由驱动创建，不能使用文件创建语义。

#### dwFlagsAndAttributes

决定句柄使用同步还是异步 I/O：

- `0`：同步句柄。调用线程会阻塞到操作完成。
- `FILE_FLAG_OVERLAPPED`：异步句柄。每次 I/O 必须提供独立的 `OVERLAPPED`。

管理工具可以使用同步句柄；长期运行的监控程序、GUI 和 Windows 服务建议使用异步句柄。

#### hTemplateFile

设备句柄不使用模板文件，应传 `NULL`。

#### 返回值

- 成功：返回有效句柄。
- 失败：返回 `INVALID_HANDLE_VALUE`。

失败后应立即调用 `GetLastError`。常见原因：

- `ERROR_FILE_NOT_FOUND`：驱动未安装、服务未启动或设备路径拼写错误。
- `ERROR_ACCESS_DENIED`：当前进程无权访问控制设备。
- `ERROR_SHARING_VIOLATION`：共享模式与已有句柄冲突。

### DeviceIoControl

`DeviceIoControl` 用于向驱动发送 IOCTL 管理请求。它负责在用户态程序和驱动之间传递
输入结构体、输出结构体和实际返回长度。

#### hDevice

使用 `CreateFileW` 返回的控制设备句柄。句柄申请的访问权限必须满足 IOCTL 定义中的
`FILE_READ_DATA`、`FILE_WRITE_DATA` 要求。

#### dwIoControlCode

指定要执行的命令。

monitor 支持：

| IOCTL | 作用 |
|---|---|
| `COM_MONITOR_IOCTL_ADD_PORT` | 将 COM1 到 COM256 加入监控名单。 |
| `COM_MONITOR_IOCTL_REMOVE_PORT` | 从监控名单删除端口，停止产生新事件。 |
| `COM_MONITOR_IOCTL_QUERY_PORTS` | 查询配置的端口、设备是否存在以及是否正在监控。 |

virtual 支持：

| IOCTL | 作用 |
|---|---|
| `COM_VIRTUAL_IOCTL_CLAIM_DATA_CHANNEL` | 将当前句柄声明为系统唯一的数据控制端。 |
| `COM_VIRTUAL_IOCTL_ADD_PORT` | 创建虚拟串口；请求端口为 `0` 时自动分配，`1..=256` 时创建指定端口。 |
| `COM_VIRTUAL_IOCTL_REMOVE_PORT` | 删除虚拟串口；端口为 `1..=256` 时删除指定端口，为 `0` 时原子删除全部虚拟串口。 |
| `COM_VIRTUAL_IOCTL_QUERY_PORTS` | 查询当前创建的全部虚拟串口。 |

#### lpInBuffer 和 nInBufferSize

分别表示输入缓冲区地址和输入字节数：

- IOCTL 无输入时，地址传 `NULL`，长度传 `0`。
- IOCTL 有输入时，传入对应协议结构体的地址和完整尺寸。
- 所有保留字段必须清零。
- 端口名称和端口编号必须满足协议范围。

本项目的 IOCTL 使用 `METHOD_BUFFERED`。I/O Manager 会复制用户输入，但在异步调用完成前，
调用方仍不应复用或释放相关缓冲区。

#### lpOutBuffer 和 nOutBufferSize

分别表示输出缓冲区地址和容量：

- 无输出的命令传 `NULL, 0`。
- 查询命令必须提供足以容纳完整结果结构的缓冲区。
- 输出缓冲区过小通常返回 `ERROR_INSUFFICIENT_BUFFER`。
- 返回成功后仍须检查实际返回长度和结果中的 Count、RecordSize 等字段。

#### lpBytesReturned

同步调用完成时，接收驱动实际写入输出缓冲区的字节数。

调用方不能只根据 `BOOL` 返回值认定输出结构完整，还要确认：

- 实际长度达到最小结构尺寸。
- RecordSize、Count 等字段没有超出缓冲区范围。

#### lpOverlapped

- 同步句柄传 `NULL`。
- 使用 `FILE_FLAG_OVERLAPPED` 打开的句柄必须传有效 `OVERLAPPED`。

异步调用返回零且 `GetLastError()` 为 `ERROR_IO_PENDING` 时，请求已经提交成功，
只是尚未完成。

#### ADD_PORT 的等待行为

virtual 的 `ADD_PORT` 不只创建一个编号。它会等待功能驱动完成设备接口、
`\DosDevices\COMn` 符号链接和 `SERIALCOMM` 注册，内部最长等待约 10 秒。

因此：

- 不建议在 GUI 主线程执行同步 `ADD_PORT`。
- 异步调用应准备好超时和取消逻辑。
- 成功后应使用返回的 AssignedPort，而不是假设请求编号一定被采用。

### ReadFile

`ReadFile` 从句柄对应的设备读取数据。相同 API 在不同设备句柄上的语义不同：

| 句柄 | 读取内容 |
|---|---|
| `\\.\com-monitor` | 各监控端口产生的 TX/RX 事件记录。 |
| `\\.\com-virtual` 数据通道 | 普通串口程序写入虚拟 COM 的数据帧。 |

#### lpBuffer

指向接收数据的缓冲区。monitor 和 virtual 控制设备都可能一次返回多条记录，建议使用
能够容纳多条最大记录的缓冲区，例如 64 KiB。

#### nNumberOfBytesToRead

表示缓冲区容量，不是期望驱动必须返回的固定长度。

如果缓冲区连一条完整记录都放不下，驱动会返回缓冲区过小。驱动不会为了适应小缓冲区而
返回半条协议记录。

#### lpNumberOfBytesRead

同步读取完成后接收实际读取长度。解析时只能访问该长度范围内的数据。

异步读取通常在调用开始时不使用该参数，而是在请求完成后通过
`GetOverlappedResult` 获取实际长度。

#### lpOverlapped

同步句柄传 `NULL`；异步句柄传当前读取请求专用的 `OVERLAPPED`。

#### 阻塞行为

- 同步读取：没有数据时调用线程阻塞。
- 异步读取：通常返回 `ERROR_IO_PENDING`，线程可以继续处理其他工作。
- 关闭句柄或调用 `CancelIoEx` 会取消挂起读取。

#### monitor 事件解析

一次读取可能包含多条事件。每条事件包含事件头、payload 和 8 字节对齐填充。

解析时必须依次检查：

1. 剩余长度能否容纳事件头。
2. Magic 是否正确。
3. RecordSize 是否位于当前读取缓冲区范围内。
4. PayloadSize 是否没有超过当前 RecordSize。
5. 按 RecordSize 移动到下一条记录。

不能只按固定头部大小与 PayloadSize 移动，因为 RecordSize 还包含对齐填充。

monitor 事件方向：

- TX：应用向 COM 设备写入数据。
- RX：应用从 COM 设备读取完成。

单事件最多保存 4096 字节。超过限制时 payload 被截断，同时保留原始数据长度并设置
Truncated 标志。读取者太慢导致旧事件被覆盖时，会设置 ReaderOverflow 标志。

#### virtual 数据帧解析

读取 `com-virtual` 前必须先通过 `CLAIM_DATA_CHANNEL` 声明当前句柄为数据通道。
系统中同一时刻只能有一个数据通道所有者。

普通串口程序一次写入可能拆成多个帧：

- 第一帧设置 BEGIN。
- 中间和后续帧设置 CONTINUE。
- 最后一帧设置 END。
- 单帧消息同时设置 BEGIN 和 END。
- 同一次写入的所有帧具有相同 WriteId。
- Sequence 应连续递增。

控制端需要按 Port、WriteId、Sequence 和 Flags 重组完整消息。

### WriteFile

`WriteFile` 把数据写入 virtual 数据通道：

| 句柄 | 写入含义 |
|---|---|
| `\\.\com-virtual` 数据通道 | 向指定虚拟 COM 注入接收数据。 |

#### 向 com-virtual 写入

写入缓冲区不是裸 payload，而是一条完整记录：

```text
COM_VIRTUAL_FRAME_HEADER + payload + 8 字节对齐填充
```

记录必须满足：

- Magic 正确。
- Direction 为 `ComVirtualControllerToCom`。
- Port 位于 1 到 256。
- 单帧 PayloadSize 不超过 4096 字节。
- RecordSize 等于 `align8(固定帧头大小 + PayloadSize)`。
- 对齐填充字节清零。
- 大消息拆成多个帧，所有分片使用同一个 WriteId。

同步成功后还应检查实际写入长度是否等于整条 RecordSize。

如果目标端口 RX 队列没有足够空间，写请求会保持挂起，直到普通串口程序读走数据。
驱动不会静默丢弃注入数据。

### OVERLAPPED

`OVERLAPPED` 描述一次异步 I/O。句柄通过 `FILE_FLAG_OVERLAPPED` 打开后，每次
`ReadFile`、`WriteFile` 和 `DeviceIoControl` 都必须提供一个有效的 `OVERLAPPED`。

常用字段：

| 字段 | 说明 |
|---|---|
| `Internal` / `InternalHigh` | 由系统维护，调用方不要修改。 |
| `Offset` / `OffsetHigh` | 文件偏移；控制设备和串口流通常不使用，应保持 0。 |
| `hEvent` | 请求完成时变为有信号的事件句柄。 |

使用规则：

- 先将整个结构清零。
- 通过 `CreateEventW` 为当前请求创建事件。
- 每个并发请求使用独立的 `OVERLAPPED` 和事件。
- 请求完成前不能复用或释放结构体。
- 请求完成前不能释放、移动或修改相关输入/输出缓冲区。
- `ERROR_IO_PENDING` 表示请求正在执行，不是最终失败。

### CreateEventW

`CreateEventW` 用于创建 `OVERLAPPED.hEvent`：

- `lpEventAttributes` 通常为 `NULL`。
- `bManualReset` 建议为真，由调用方控制重置时机。
- `bInitialState` 应为假，事件初始处于无信号状态。
- `lpName` 通常为 `NULL`，不需要跨进程命名事件。

返回 `NULL` 表示创建失败。事件句柄用完后必须调用 `CloseHandle`。

### WaitForSingleObject

`WaitForSingleObject` 等待异步请求的事件：

| 返回值 | 说明 |
|---|---|
| `WAIT_OBJECT_0` | 事件已触发，请求已经进入完成状态。 |
| `WAIT_TIMEOUT` | 等待超时，但 I/O 仍可能在内核中执行。 |
| `WAIT_FAILED` | 等待函数失败，应立即调用 `GetLastError`。 |

等待超时不等于 I/O 已取消。调用方可以继续等待，也可以调用 `CancelIoEx` 请求取消。

不建议无限阻塞 GUI 主线程。监控程序可以在工作线程等待，或者使用线程池 I/O、
I/O Completion Port 等更高层异步机制。

### GetOverlappedResult

`GetOverlappedResult` 获取异步 I/O 的最终状态和实际传输长度：

- `hFile` 必须是提交该请求的同一个设备句柄。
- `lpOverlapped` 必须是提交请求时使用的同一个结构。
- `lpNumberOfBytesTransferred` 接收实际读取、写入或 IOCTL 输出长度。
- `bWait=TRUE` 时函数会等待请求完成。
- `bWait=FALSE` 时只查询当前状态。

即使事件已经触发，也应调用 `GetOverlappedResult` 获取最终成功/失败状态，而不能只根据
事件有信号就认定操作成功。

### CancelIoEx

`CancelIoEx` 请求取消已经提交但尚未完成的 I/O：

- 传入具体 `OVERLAPPED`：只取消对应请求。
- 传入 `NULL`：请求取消该句柄上的全部当前进程 I/O。

取消调用返回后，请求不一定已经结束。调用方仍应等待事件或调用
`GetOverlappedResult(..., TRUE)`，确认驱动不再访问 `OVERLAPPED` 和缓冲区。

最终结果通常为 `ERROR_OPERATION_ABORTED`。如果请求在取消前恰好完成，也可能返回成功。

### CloseHandle

`CloseHandle` 用于释放：

- monitor 控制句柄；
- virtual 管理句柄；
- virtual 数据通道句柄；
- `OVERLAPPED` 使用的事件句柄。

推荐顺序：

1. 通知业务线程停止提交新请求。
2. 使用 `CancelIoEx` 取消挂起请求。
3. 等待工作线程和所有 I/O 完成。
4. 关闭设备句柄。
5. 关闭事件句柄。

关闭设备句柄会取消该句柄上的挂起 I/O。关闭 virtual 数据通道所有者句柄后，
系统唯一的数据通道声明被释放，其他进程可以重新声明。

不要关闭 `INVALID_HANDLE_VALUE`，不要重复关闭同一个句柄，也不要在其他线程仍使用句柄时
提前关闭。

### GetLastError 和 FormatMessageW

Win32 API 返回失败后，应立即调用并保存 `GetLastError`，避免后续 API 覆盖线程错误码。

`FormatMessageW` 可以把错误码转换成 Windows 系统错误文本，便于日志和诊断。驱动返回的
NTSTATUS 会由 Windows I/O Manager 映射为对应 Win32 错误码。

常见错误：

| 错误 | 说明 |
|---|---|
| `ERROR_FILE_NOT_FOUND` | 控制设备不存在，通常是驱动未安装或服务未启动。 |
| `ERROR_ACCESS_DENIED` | 当前进程无权访问控制设备。 |
| `ERROR_SHARING_VIOLATION` | virtual 数据通道已被其他句柄声明。 |
| `ERROR_INSUFFICIENT_BUFFER` | IOCTL 或读取缓冲区无法容纳完整结果。 |
| `ERROR_INVALID_PARAMETER` | 端口、结构体、帧长度、方向或标志无效。 |
| `ERROR_IO_PENDING` | 异步请求正在执行，不是最终错误。 |
| `ERROR_OPERATION_ABORTED` | 请求已被取消。 |
| `ERROR_DEVICE_NOT_CONNECTED` | 虚拟端口正在删除或已经不存在。 |

## 推荐调用流程

### 串口监控

1. 使用 `CreateFileW` 打开 `\\.\com-monitor`。
2. 使用 `DeviceIoControl(ADD_PORT)` 添加要监控的 COM 口。
3. 使用 `DeviceIoControl(QUERY_PORTS)` 查询设备存在和实际监控状态。
4. 使用 `ReadFile` 持续读取并解析 TX/RX 事件。
5. 使用 `DeviceIoControl(REMOVE_PORT)` 停止产生新事件。
6. 使用 `CancelIoEx` 结束挂起读取。
7. 使用 `CloseHandle` 释放控制句柄和事件句柄。

添加当前不存在的 COM 口也是合法的。设备以后出现并被 PnP 枚举后会自动开始采集。
监控名单只在本次驱动加载期间有效，系统重启后需要重新配置。

### 虚拟串口控制

1. 使用 `CreateFileW` 打开 `\\.\com-virtual` 管理句柄。
2. 使用 `DeviceIoControl(ADD_PORT)` 创建虚拟串口。
3. 打开第二个 `\\.\com-virtual` 句柄。
4. 使用 `DeviceIoControl(CLAIM_DATA_CHANNEL)` 声明数据通道。
5. 对数据句柄使用 `ReadFile`，读取普通串口程序写入虚拟 COM 的数据。
6. 对数据句柄使用 `WriteFile`，向虚拟 COM 的 RX 队列注入数据。
7. 停止数据线程，取消挂起 I/O 并关闭数据句柄。
8. 使用管理句柄调用 `DeviceIoControl(REMOVE_PORT)` 删除虚拟串口。
9. 关闭管理句柄。

管理 IOCTL 可以由多个句柄调用，但数据通道在整个系统中只能有一个所有者。

## 虚拟串口接口补充

虚拟串口公共 ABI 源码位于 `abi\src\virtual_port.rs`，包含：

- `CLAIM_DATA_CHANNEL`
- `ADD_PORT`（`RequestedPort=0` 为自动分配，`1..=256` 为指定端口号）
- `REMOVE_PORT`（`port=1..=256` 删除指定虚拟串口，`port=0` 原子删除全部活动虚拟串口；当前无端口时直接返回 `STATUS_SUCCESS`）
- `QUERY_PORTS`

第三方程序写入 COMx 的数据通过 virtual 数据控制句柄的 `ReadFile` 读出；
控制端将 `COM_VIRTUAL_FRAME_HEADER + payload` 传给 `WriteFile`，数据会成为
目标 COMx 的接收数据。

单帧 payload 最大 4096 字节，记录按 8 字节对齐。端口只存在于本次驱动加载期间，
Windows 重启或驱动重载后列表为空。

`com_virtual.sys` 在内核启动阶段自行完成 `GUID_DEVINTERFACE_COMPORT`、`\DosDevices\COMn`、
`HARDWARE\DEVICEMAP\SERIALCOMM`、`PortName` 以及 `DEVPKEY_DEVICE_FRIENDLY_NAME`（`com-virtual (COMn)`）的注册，
并实现标准串口 IOCTL（波特率、数据位/校验位/停止位、超时、握手、DTR/RTS、Purge、WaitMask、Modem/Comm 状态等）。
波特率和握手参数会保存并可回读，但虚拟驱动不模拟物理速率限制，也不执行 RTS/CTS 或 XON/XOFF 流控。

请先在测试机启用测试签名，并使用 Driver Verifier 的 I/O、IRQL、Pool、
PnP/Power 和 Force pending I/O 检查后再部署。
