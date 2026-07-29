# SerialPort.Helper drivers

本目录是 SerialPort.Helper 的统一 Rust/KMDF 驱动 workspace，包含两个
Windows 10 1903+ x64 驱动：

- `com-tool`：Ports 类全局 Upper Filter、根枚举虚拟串口总线、端口管理和
  两套 Win32 控制设备；
- `com-virtual`：虚拟串口的 Ports 类功能驱动。

`com-monitor-core` 和 `com-virtual-abi` 是静态链接到驱动的内部库，不生成
`.sys`。
所有驱动使用 KMDF 1.25，`windows-drivers-rs` 固定在提交
`66223e9310a2fd1e9755c064228f4abd62a8c21f`。

## 目录

```text
.
├── crates
│   ├── com-monitor             # com-tool 的监控核心
│   ├── com-virtual-abi
│   ├── com-virtual-bus         # 生成 com_tool.sys
│   └── com-virtual-port        # 生成 com_virtual.sys
├── inf
│   ├── com_tool.inx
│   └── com_virtual.inx
├── include
├── docs
├── tests
└── scripts
    ├── build.ps1
    └── sign-test.ps1
```

monitor 的接口、实现和验证说明见 `docs\monitor.md`；虚拟串口的完整帧格式和
调用约束见 `docs\protocol.md`。

## 构建与打包

要求 Rust MSVC、LLVM、Visual Studio Build Tools、Windows SDK/WDK 和
`x86_64-pc-windows-msvc` target：

```powershell
rustup target add x86_64-pc-windows-msvc
Set-Location C:\SerialPortHelper\driver
.\scripts\build.ps1 -CheckOnly
.\scripts\build.ps1
```

也可以使用仓库的 cargo-make 任务：

```powershell
cargo make driver-check
cargo make driver-package
cargo make sign-test
```

统一构建会生成两个 `.sys`、验证两个 INF 并生成两个 catalog，输出布局保持为：

```text
C:\SerialPortHelper\installer
```

构建脚本还会把 `include\com_virtual.h` 和 `docs\protocol.md` 复制到统一安装包。

## 测试签名

`scripts\sign-test.ps1` 默认读取固定测试私钥
`installer\com-monitor-test.pfx`，一次签署：

- `com_tool.cat`
- `com_virtual.cat`

如需生成测试证书，请在管理员 PowerShell 中运行：

```powershell
C:\SerialPortHelper\installer\create-test-certificate.ps1 -ForceNew
```

PFX 密码不写入脚本，签名时通过安全提示、`-PfxPassword` 或
`SERIAL_PORT_HELPER_PFX_PASSWORD` CI 环境变量提供。也可以通过
`-Thumbprint` 改用当前用户 `Personal` 证书库中的私钥。

公开证书保存在 `installer\driver-test.cer`。测试机仍须信任该证书并以
Test Signing 模式启动。

## 安装与卸载

管理员 PowerShell：

```powershell
C:\SerialPortHelper\installer\install.ps1
C:\SerialPortHelper\installer\uninstall.ps1
```

统一安装器会验证三个 CAT 使用同一签名者，并只导入匹配的公共 `.cer` 到本机
Root 和 TrustedPublisher，不复制或导入 PFX 私钥。

## 虚拟串口控制接口

控制程序使用标准 Win32 API 打开：

```c
CreateFileW(L"\\\\.\\com-virtual", ...);
```

公共 ABI 位于 `include\com_virtual.h`：

- `GET_VERSION`
- `CLAIM_DATA_CHANNEL`
- `ADD_PORT`（`RequestedPort=0` 为自动分配）
- `REMOVE_PORT`
- `QUERY_PORTS`

数据控制端必须先声明数据通道。同一时刻只有一个数据控制端；管理 IOCTL
仍可由其他句柄调用。第三方程序写入 COMx 的数据通过控制句柄 `ReadFile`
读出；控制端将 `COM_VIRTUAL_FRAME_HEADER + payload` 传给 `WriteFile`，
数据会成为目标 COMx 的接收数据。

单帧 payload 最大 4096 字节，记录按 8 字节对齐。端口只存在于本次驱动
加载期间，Windows 重启或驱动重载后列表为空。

端口注册 `GUID_DEVINTERFACE_COMPORT`、`\DosDevices\COMn` 和
`HARDWARE\DEVICEMAP\SERIALCOMM`，并实现 `System.IO.Ports.SerialPort`
常用的串口 IOCTL。波特率和握手参数会保存并可查询，但虚拟驱动不模拟物理
速率限制，也不执行 RTS/CTS 或 XON/XOFF 流控。

请先在测试机启用测试签名，并使用 Driver Verifier 的 I/O、IRQL、Pool、
PnP/Power 和 Force pending I/O 检查后再部署。
