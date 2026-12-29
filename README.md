## 简介

`laolaolulu.serialport` 是一套面向 Windows x64 的串口监控与虚拟串口解决方案。项目包含 KMDF 内核驱动、驱动安装包，以及 .NET 和 Rust 两套用户态 SDK。项目除架构设计，代码 80% 由 AI 完成，欢迎提各种需求 issues；不是玩具项目，服务于 [通信调试仿真](https://github.com/laolaolulu/debug-comm) 项目；求 Windows 驱动证书赞助。

主要功能：

- **无侵入串口监控**：在不占用串口的前提下，通过 `Ports` 类 Upper Filter 实时捕获物理串口、常见 USB 转串口以及本项目自身创建的虚拟串口的 TX/RX 数据。
- **动态虚拟串口**：支持指定串口号或自动分配创建虚拟串口，兼容标准 Win32 串口通信工具，支持查询虚拟串口列表、按端口号单个删除或不传参一键删除全部虚拟串口，并可通过数据通道直接收发数据。

### 串口监控支持范围说明

当前串口监控基于 Windows `Ports` 设备类（设备管理器“端口 (COM 和 LPT)”）的 PnP Upper Filter 实现：

- **支持**：主板原生串口、PCIe 串口卡、常见 USB 转串口芯片（CH340/CH341、CP210x、FT232 等 VCP 串口模式、PL2303、标准 USB CDC-ACM `usbser.sys`）以及本项目自带的 `com-virtual` 虚拟串口。
- **不支持**：其他第三方虚拟串口工具创建的虚拟串口（例如 ELTIMA VSPD、`com0com` 等使用自定义设备类、独立非 PnP 设备对象或绕开标准 PnP 驱动栈的实现）、归类在“调制解调器（Modem）”下的端口，以及直接走芯片专有驱动接口（如 FTDI D2XX）而非标准 COM 串口的通信。
- 驱动安装时若已有物理/USB 串口被其他程序占用导致无法重启设备栈，需关闭占用程序并重新插拔设备（或重启系统）后才能附加监控。

## 驱动与 SDK 职责边界

- **驱动层（`driver\`）**：负责内核态状态机、标准串口 IOCTL、`GUID_DEVINTERFACE_COMPORT` / `\DosDevices\COMn` / `SERIALCOMM` / `DEVPKEY_DEVICE_FRIENDLY_NAME` 设备属性注册，以及按端口或全量（`port == 0`）原子移除虚拟串口。
- **SDK 层（`sdk-net\`、`sdk-rust\`）**：保持两套 SDK 行为对齐，作为薄 ABI 封装提供会话管理、驱动完整性检测与自动部署、Windows `ComDB`（`msports.dll`）占号协调及数据帧重组，不越界修改内核设备属性。

## 驱动安装与卸载

当前发布包使用测试签名。安装和卸载均提供一键提权脚本：

### 手动安装与卸载

- 下载 [Releases](https://github.com/laolaolulu/serialport/releases) 页面的 `installer.zip` 并解压。
- 右键以管理员身份运行 `install.cmd` 完成安装：
  1. 校验驱动包与签名（正式签名或测试签名）；
  2. 若本机已安装驱动，会询问是否卸载并重新安装；
  3. 测试签名驱动若检测到当前未处于测试模式，会引导启用测试签名、暂存安装包并在重启登录管理员账户后自动续装；
  4. 遇到需要重启的退出码 `3010` 时，会提示确认是否立即重启。
- 右键以管理员身份运行 `uninstall.cmd` 完成卸载：彻底清理虚拟串口、总线设备、过滤器、驱动仓库包、服务、ComDB 占号、空注册表键、暂存目录与测试证书；若当前处于测试模式，卸载后会一次性询问是否立即重启并恢复正常模式。

### 自动安装

- SDK 初始化时（默认 `AutoInstall = true`）会自动检测驱动套件完整性，缺失时拉起内置安装脚本。

## 重新编译驱动

在项目根目录打开 PowerShell，执行以下命令即可编译两个 x64 驱动、完成测试签名，并自动将产物与脚本同步到 `installer\`、`sdk-net\DriverAssets\` 和 `sdk-rust\assets\`：

```powershell
Set-Location .\driver
cargo make sign-test
```

构建不会自动更新系统中已安装的驱动；如需更新本机驱动，请再执行 `.\installer\install.cmd`。环境准备、清理缓存和常见错误见 [驱动构建与打包](driver/README.md#构建与打包)。

## 项目结构

| 目录 | 说明 | 主要产物 |
|---|---|---|
| [`driver`](driver/README.md) | Rust/KMDF 驱动工作区，包含串口监控、虚拟串口和共享 ABI。 | `com_tool.sys`、`com_virtual.sys`、INF 和 CAT |
| [`installer`](installer/README.md) | 驱动安装、卸载、SDK 资源同步与发布打包脚本。 | 可分发的统一驱动安装包 |
| [`sdk-net`](sdk-net/README.md) | 面向 .NET 8 的 C# SDK，命名空间和 NuGet 包名为 `Laolaolulu.SerialPort`。 | `Laolaolulu.SerialPort.dll`、NuGet 包 |
| [`sdk-rust`](sdk-rust/README.md) | 面向 Rust 的 SDK，crate 名为 `laolaolulu-serialport`，代码导入名为 `laolaolulu_serialport`。 | Rust library crate |
| `tests` | 离线协议检查、实机驱动集成测试（`SerialChecks`）及安装/卸载脚本单元测试。 | 验证套件 |

### driver

`driver` 是统一的 Rust/KMDF workspace，内部包含：

- `tool`：`com-tool` 驱动 crate，生成 `com_tool.sys`。作为 Ports 类 Upper Filter 提供串口监控能力，同时负责虚拟串口根总线（`ROOT\COMVIRTUAL_BUS`）、端口管理和控制设备。
- `virtual`：`com-virtual` 驱动 crate，生成 `com_virtual.sys`，作为虚拟串口的 Ports 类功能驱动。
- `monitor`：`com-monitor` 串口监控核心库，静态链接到 `com-tool`，不单独生成 `.sys`。
- `abi`：`com-abi` 库，保存驱动与用户态 SDK 共用的 ABI 定义，包含 monitor 和 virtual 两组协议。
- `support`：`com-support` 库，提供驱动共用的 KMDF 上下文、请求和同步安全封装。

驱动向用户态公开两个控制设备：

| 控制设备 | 功能 |
|---|---|
| `\\.\com-monitor` | 配置监控端口并读取 TX/RX 事件。 |
| `\\.\com-virtual` | 创建、查询、删除虚拟串口（支持单个或全部删除）并收发虚拟串口数据。 |

完整的 Win32 API、IOCTL、异步 I/O 和数据帧说明见 [`driver/README.md`](driver/README.md)。

### installer

`installer` 保存驱动发布和部署所需的文件与 PowerShell 脚本：

- `install.cmd` / `install.ps1`：校验驱动包、检测已安装状态、引导测试模式并安装 `com-tool` 与 `com-virtual`。
- `uninstall.cmd` / `uninstall.ps1`：彻底卸载两项驱动、清理残留状态并可选关闭测试模式恢复正常启动。
- `prepare-sdk-assets.ps1`：把已签名驱动、证书和安装/卸载脚本同步到两套 SDK 的内置资源目录（`driver\sign-test.ps1` 默认自动调用）。
- `package-release.ps1`：生成不包含私钥的驱动发布压缩包。

详细流程与退出码说明见 [`installer/README.md`](installer/README.md)。

### sdk-net

`sdk-net` 提供 .NET 8 Windows SDK，项目文件为 [`laolaolulu.serialport.csproj`](sdk-net/laolaolulu.serialport.csproj)：

```csharp
using Laolaolulu.SerialPort;
```

所有功能从 `SerialPortHelperSession.InitializeAsync()` 开始。详细用法见 [`sdk-net/README.md`](sdk-net/README.md)。

### sdk-rust

`sdk-rust` 提供等价的 Rust SDK：

```toml
[dependencies]
laolaolulu-serialport = "0.1"
```

```rust
use laolaolulu_serialport::{Options, Session};
```

所有功能从 `Session::initialize()` 开始。详细用法见 [`sdk-rust/README.md`](sdk-rust/README.md)。

## 模块关系

```mermaid
flowchart TB
    APP["用户应用"]
    NET["sdk-net<br/>Laolaolulu.SerialPort"]
    RUST["sdk-rust<br/>laolaolulu-serialport"]
    INSTALLER["installer<br/>安装、卸载和资源同步"]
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

两套 SDK 使用同一组驱动 ABI，并内置相同的驱动安装资源。应用通常只需选择 .NET SDK 或 Rust SDK，无需直接调用 Win32 驱动接口。

## 测试验证

```powershell
# 离线 + 实机虚拟串口与监控集成测试（需已安装驱动）
dotnet run --project .\tests\SerialChecks\SerialChecks.csproj -- --live

# Rust SDK 单元测试
cargo test --manifest-path .\sdk-rust\Cargo.toml

# 安装/卸载脚本隔离单元测试
.\tests\installer-guidance.ps1
.\tests\uninstall-state.ps1
```

## 运行环境

- Windows 10 版本 1903 或更高版本（x64）。
- 驱动当前使用 KMDF 1.25。
- 构建驱动需要 Rust MSVC toolchain、LLVM、Visual Studio Build Tools、版本完全匹配的 Windows SDK/WDK 和 `x86_64-pc-windows-msvc` target。
- 使用测试签名驱动时，Windows 必须以 Test Signing 模式启动。
