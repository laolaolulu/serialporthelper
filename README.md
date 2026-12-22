## 简介

`laolaolulu.serialport` 是一套面向 Windows x64 的串口监控与虚拟串口解决方案。项目包含
KMDF 内核驱动、驱动安装包，以及 .NET 和 Rust 两套用户态 SDK。项目除架构设计，代码80%由AI完成，欢迎提各种需求issues；不是玩具项目，服务于 [通信调试仿真](https://github.com/laolaolulu/debug-comm) 项目；求windows驱动证书赞助；

主要功能：

- 不占用串口的前提下监控串口数据
- 动态创建虚拟串口，并可以直接收发虚拟串口数据

## 驱动安装

当前发布包使用测试签名。运行 install.cmd 后按提示选择是否启用测试签名，重启后登录管理员账户继续安装。测试驱动运行期间需保持测试模式。

### 手动安装

- 下载 [Releases](https://github.com/laolaolulu/serialport/releases) 页面的`installer.zip`文件并解压
- 右键管理员执行`install.cmd`完成驱动安装
- 右键管理员执行`uninstall.cmd`完成驱动卸载

### 自动安装

- sdk初始化时会自动检测驱动是否安装，并自动安装

## 重新编译驱动

在项目根目录打开 PowerShell，执行以下命令即可编译两个 x64 驱动并完成测试签名。

```powershell
Set-Location .\driver
cargo make sign-test
```

驱动包输出到项目根目录下的 `installer\`。构建不会自动更新系统中已安装的驱动。环境准备、清理缓存和常见错误见[驱动构建与打包](driver/README.md#构建与打包)。

## 项目结构

仓库包含以下四个主要目录：

| 目录 | 说明 | 主要产物 |
|---|---|---|
| [`driver`](driver/README.md) | Rust/KMDF 驱动工作区，包含串口监控、虚拟串口和共享 ABI。 | `com_tool.sys`、`com_virtual.sys`、INF 和 CAT |
| [`installer`](installer/README.md) | 驱动安装、卸载、测试证书、签名及 SDK 资源准备脚本。 | 可分发的驱动安装包 |
| [`sdk-net`](sdk-net/README.md) | 面向 .NET 8 的 C# SDK，命名空间和 NuGet 包名为 `Laolaolulu.SerialPort`。 | `Laolaolulu.SerialPort.dll`、NuGet 包 |
| [`sdk-rust`](sdk-rust/README.md) | 面向 Rust 的 SDK，crate 名为 `laolaolulu-serialport`，代码导入名为 `laolaolulu_serialport`。 | Rust library crate |

### driver

`driver` 是统一的 Rust/KMDF workspace，内部包含：

- `tool`：`com-tool` 驱动 crate，生成 `com_tool.sys`。作为 Ports 类 Upper Filter 提供串口监控能力，同时负责虚拟串口根总线、端口管理和控制设备。
- `virtual`：`com-virtual` 驱动 crate，生成 `com_virtual.sys`，作为虚拟串口的 Ports 类功能驱动。
- `monitor`：`com-monitor` 串口监控核心库，静态链接到 `com-tool`，不单独生成 `.sys`。
- `abi`：`com-abi` 库，保存驱动与用户态 SDK 共用的 ABI 定义，包含 monitor 和 virtual 两组协议。
- `support`：`com-support` 库，提供驱动共用的 KMDF 上下文、请求和同步安全封装。

驱动向用户态公开两个控制设备：

| 控制设备 | 功能 |
|---|---|
| `\\.\com-monitor` | 配置监控端口并读取 TX/RX 事件。 |
| `\\.\com-virtual` | 创建、查询、删除虚拟串口并收发虚拟串口数据。 |

底层调用使用 `CreateFileW`、`DeviceIoControl`、`ReadFile`、`WriteFile`、
`CancelIoEx` 和 `CloseHandle`。完整的 Win32 API、IOCTL、异步 I/O 和数据帧说明见
[`driver/README.md`](driver/README.md)。

### installer

`installer` 保存驱动发布和部署所需的文件与 PowerShell 脚本：

- `install.ps1`：验证驱动包并安装 `com-tool` 和 `com-virtual`。
- `uninstall.ps1`：删除虚拟串口并卸载两项驱动。
- `driver/sign-test.ps1`：自动创建或复用本地 WDR 测试证书并签名。
- `prepare-sdk-assets.ps1`：把已签名驱动及安装脚本同步到两套 SDK 的内置资源目录。
- `package-release.ps1`：生成不包含私钥的驱动发布压缩包。

开发阶段使用自动生成的测试签名证书。私钥只保存在构建用户的证书库中；发布包只携带
匹配的公开证书、已签名的 SYS、INF、CAT 和安装脚本。详细文件要求见
[`installer/README.md`](installer/README.md)。

### sdk-net

`sdk-net` 提供 .NET 8 Windows SDK。项目文件为
[`laolaolulu.serialport.csproj`](sdk-net/laolaolulu.serialport.csproj)，对外使用标准 C#
命名空间：

```csharp
using Laolaolulu.SerialPort;
```

所有功能从 `SerialPortHelperSession.InitializeAsync()` 开始。初始化过程会检查系统架构、
驱动服务、Ports Upper Filter 和虚拟根总线；驱动不完整时，默认请求管理员权限并运行
SDK 内置的自动安装脚本。

串口监控、虚拟串口、取消、超时及完整中文示例见
[`sdk-net/README.md`](sdk-net/README.md)。

### sdk-rust

`sdk-rust` 提供等价的 Rust API。依赖名称和代码导入名称分别为：

```toml
[dependencies]
laolaolulu-serialport = "0.1"
```

```rust
use laolaolulu_serialport::{Options, Session};
```

所有功能从 `Session::initialize()` 开始，同样支持驱动完整性检查和自动安装。串口监控、
虚拟串口、错误处理及完整中文示例见
[`sdk-rust/README.md`](sdk-rust/README.md)。

## 模块关系

```mermaid
flowchart TB
    APP["用户应用"]
    NET["sdk-net<br/>Laolaolulu.SerialPort"]
    RUST["sdk-rust<br/>laolaolulu-serialport"]
    INSTALLER["installer<br/>安装、签名和资源准备"]
    TOOL["com_tool.sys<br/>监控、总线和端口管理"]
    VIRTUAL["com_virtual.sys<br/>虚拟串口功能驱动"]
    SERIAL["Windows 物理/虚拟 COM 设备"]

    APP --> NET
    APP --> RUST
    NET --> TOOL
    NET --> VIRTUAL
    RUST --> TOOL
    RUST --> VIRTUAL
    INSTALLER --> TOOL
    INSTALLER --> VIRTUAL
    TOOL --> SERIAL
    TOOL --> VIRTUAL
    VIRTUAL --> SERIAL
```

两套 SDK 使用同一组驱动 ABI，并内置相同的驱动安装资源。应用通常只需选择 .NET SDK
或 Rust SDK，无需直接调用 Win32 驱动接口。

## 运行环境

- Windows 10 版本 1903 或更高版本。
- x64 系统。
- 驱动当前使用 KMDF 1.25。
- 构建驱动需要 Rust MSVC toolchain、LLVM、Visual Studio Build Tools、
  版本完全匹配的 Windows SDK/WDK 和 `x86_64-pc-windows-msvc` target。
- 使用测试签名驱动时，Windows 必须以 Test Signing 模式启动。

