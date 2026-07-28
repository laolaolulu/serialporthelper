# com-virtual

`com-virtual` 是使用 Rust 和 KMDF 1.25 实现的动态虚拟串口驱动，作者和
Provider 均为 `laolaolulu`。它由两个驱动组成：

- `com-virtual`：根枚举虚拟总线、动态端口管理和数据桥接控制设备；
- `com-virtual-port`：Ports 类功能驱动，使端口显示在设备管理器的
  “端口 (COM 和 LPT)”中并支持标准串口 API。

目标平台为 Windows 10 1903+ x64。依赖固定在
`microsoft/windows-drivers-rs` 提交
`66223e9310a2fd1e9755c064228f4abd62a8c21f`。

## 构建

要求 Rust MSVC、LLVM、Visual Studio Build Tools、Windows SDK/WDK 和
`x86_64-pc-windows-msvc` target：

```powershell
rustup target add x86_64-pc-windows-msvc
.\scripts\build.ps1 -CheckOnly
.\scripts\build.ps1
.\scripts\sign-test.ps1
```

打包输出位于 `C:\SerialPortHelper\driver-virtual-installer`。签名脚本优先使用
`COM_VIRTUAL_TEST_CERT_THUMBPRINT`，否则读取现有
`driver-installer\com-monitor-test-thumbprint.txt`，因此与 `com-monitor`
使用同一测试证书。

管理员 PowerShell：

```powershell
C:\SerialPortHelper\driver-virtual-installer\install.ps1 -TrustTestCertificate
C:\SerialPortHelper\driver-virtual-installer\uninstall.ps1
```

`-TrustTestCertificate` 只导入与两个 CAT 签名者一致的公共 `.cer` 到本机 Root 和
TrustedPublisher，不复制或导入 PFX 私钥。

## 控制接口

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

完整帧格式和调用约束见 `docs\protocol.md`。构建脚本会把头文件和协议文档一并复制到
`driver-virtual-installer`。

数据控制端必须先声明数据通道。同一时刻只有一个数据控制端；管理 IOCTL
仍可由其他句柄调用。第三方程序写入 COMx 的数据通过控制句柄 `ReadFile`
读出；控制端将 `COM_VIRTUAL_FRAME_HEADER + payload` 传给 `WriteFile`，
数据会成为目标 COMx 的接收数据。

单帧 payload 最大 4096 字节，记录按 8 字节对齐。端口只存在于本次驱动
加载期间，Windows 重启或驱动重载后列表为空。

## 串口兼容性

端口注册 `GUID_DEVINTERFACE_COMPORT`、`\DosDevices\COMn` 和
`HARDWARE\DEVICEMAP\SERIALCOMM`，并实现 `System.IO.Ports.SerialPort`
常用的串口 IOCTL。波特率和握手参数会保存并可查询，但虚拟驱动不模拟物理
速率限制，也不执行 RTS/CTS 或 XON/XOFF 流控。

`ADD_PORT` 最长等待 10 秒，只有 Ports 功能驱动完成 COM 接口初始化后才返回 Ready。
显式编号若已被本驱动或现有 DOS COM 设备占用会直接失败；AUTO 会从 COM1 到 COM256
查找首个当前可用编号。出站环和端口 RX FIFO 满时，相应 I/O 会挂起形成背压。

请先在测试机启用测试签名，并使用 Driver Verifier 的 I/O、IRQL、Pool、
PnP/Power 和 Force pending I/O 检查后再部署。
