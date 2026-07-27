# com-monitor

`com-monitor` 是一个 Rust/KMDF 1.25 编写的 **Ports 类全局 Upper Filter**。它随
COM 设备即插即用自动附加，但默认监控名单为空，因此未配置的 COM、LPT 和未知
Ports 设备只做透明异步转发。

管理员程序通过标准 Win32 API 打开：

```c
CreateFileW(L"\\\\.\\com-monitor", ...);
```

然后使用 IOCTL 动态添加、删除或查询监控端口，并通过 `ReadFile` 取得 RX/TX
事件。添加一个当前不存在的端口（例如 `COM17`）也会保留配置；设备以后插入并被
PnP 枚举后会自动开始采集，拔出后停止，重插后自动恢复。

> 这是全局类过滤器：缺陷可能影响机器上的所有串口。请先在测试机/虚拟机中使用
> 测试签名和 Driver Verifier 验证，不要直接部署到生产机器。

## 已实现功能

- `\Device\com-monitor`、`\DosDevices\com-monitor` KMDF control device；
- SDDL 仅允许 SYSTEM 和本机管理员访问；
- Ports 类 `{4D36E978-E325-11CE-BFC1-08002BE10318}` Upper Filter；
- 从每个设备的 `Device Parameters\PortName` 识别 `COM1`–`COM256`；
- 监控配置不区分大小写，可配置 `COM1`–`COM256`；
- 写请求在下发前复制，读请求在下层 completion routine 中按实际完成长度复制；
- 1024 槽、约 4 MiB 的非分页固定槽环形缓冲区；
- 单事件最多保存 4096 字节，超出时设置截断标志并保留原始长度；
- 每个控制句柄拥有独立序号游标；慢读者被覆盖时收到 overflow 标志；
- 无事件时 `ReadFile` 阻塞；关闭句柄会取消该句柄的所有挂起读取。

监控名单只存在于本次驱动加载期间，不写注册表，驱动卸载或系统重启后为空。

## 目录

```text
.
├── include/com_monitor.h          # 用户态 ABI/IOCTL/事件帧
├── examples/win32-client/main.c   # CreateFile/DeviceIoControl/ReadFile 示例
├── scripts/build.ps1              # 无需 cargo-make 的构建与打包入口
├── com_monitor.inx                # x64 primitive KMDF 驱动包
└── src
    ├── abi.rs
    ├── control.rs                 # control device、IOCTL、挂起 ReadFile
    ├── device.rs                  # PnP filter 与 PortName/存在状态
    ├── io.rs                      # 透明转发、TX/RX 捕获
    └── ring.rs                    # 监控集合与非分页环形缓冲区
```

## 构建

要求 Windows 10 1903+ x64、Rust MSVC、Visual Studio Build Tools、WDK、LLVM。
依赖固定在 `windows-drivers-rs` 提交
`66223e9310a2fd1e9755c064228f4abd62a8c21f`。

只检查/构建驱动：

```powershell
rustup target add x86_64-pc-windows-msvc
cargo check --target x86_64-pc-windows-msvc
cargo build --release --target x86_64-pc-windows-msvc
```

`cargo make` 不是 Cargo 内置命令。如果要使用仓库里的 `Makefile.toml`，先安装：

```powershell
cargo install --locked cargo-make --no-default-features --features tls-native
cargo make default --target x86_64-pc-windows-msvc
```

`cargo make` 会调用 `scripts\build.ps1`，把 Cargo 产生的 PE 驱动重命名为
`com_monitor.sys`、Stamp INF、运行
InfVerif/Inf2Cat，并生成：

```text
target\x86_64-pc-windows-msvc\release\package
```

Inf2Cat 生成的 catalog 默认没有签名。安装前必须使用受目标机器信任的代码签名
证书签署，或仅在测试机上启用测试签名并使用测试证书。

使用已导入证书存储且带私钥的测试证书签名：

```powershell
$env:COM_MONITOR_TEST_CERT_THUMBPRINT = '你的证书指纹'
cargo make sign-test
```

`sign-test` 会先重新构建驱动包，再使用 WDK SignTool 对 catalog 做 SHA-256
签名。目标测试机还必须信任该证书。

如需在本机生成专用测试证书（管理员 PowerShell）：

```powershell
C:\SerialPortHelper\driver-installer\create-test-certificate.ps1
$env:COM_MONITOR_TEST_CERT_THUMBPRINT = Get-Content `
    C:\SerialPortHelper\driver-installer\com-monitor-test-thumbprint.txt
cargo make sign-test
```

公开证书保存在 `driver-installer\com-monitor-test.cer`，带私钥的 PFX 保存在
`driver-installer\com-monitor-test.pfx`，私钥同时位于当前用户的 `Personal`
证书库。脚本还会把公开证书加入本机 Trusted Root 和 Trusted Publishers。
PFX 使用项目约定密码；该证书只能用于测试环境，请勿提交到源码仓库。

构建示例客户端（在 x64 Native Tools Command Prompt 中）：

```powershell
.\scripts\build-client.ps1
```

## 安装与卸载

以管理员身份运行：

```powershell
C:\SerialPortHelper\driver-installer\install.ps1
```

安装脚本通过 INF 安装 KMDF 内核服务，再使用
`SetupDiOpenClassRegKey + SetupInstallFromInfSection(SPINST_REGISTRY)`，以 Ports
class key 作为 `RelativeKeyRoot` 应用 INF 中的 `HKR UpperFilters` AddReg 段。
`FLG_ADDREG_APPEND` 不会覆盖现有过滤器。最后需要重启 Windows；如果
当前所有串口都允许暂时断开，也可显式执行：

```powershell
C:\SerialPortHelper\driver-installer\install.ps1 -RestartPorts
```

部分 Windows 版本不支持 `pnputil /restart-device /class Ports`。本项目改为枚举
每个 present Ports 设备并按实例 ID 重启，也可单独运行：

```powershell
C:\SerialPortHelper\driver-installer\restart-ports.ps1
```

卸载时先从类过滤器列表删除，再重启端口或 Windows：

```powershell
C:\SerialPortHelper\driver-installer\uninstall.ps1
# 重启之后，如需删除服务：
C:\SerialPortHelper\driver-installer\uninstall.ps1 -DeleteService
```

安装脚本会同时检查服务项和 Ports 类 `UpperFilters`。如果已经安装，它会询问是否
重新安装；确认后按“卸载 → 安装”的顺序执行。自动化环境可使用
`-ForceReinstall` 跳过询问。

安装器还会根据本机 `Wdf01000` runtime 补齐
`Services\com-monitor\Parameters\Wdf`。这是为兼容部分不会为 primitive driver
落实 `.Wdf` companion section 的 Windows 安装路径。

安装开始前还会查询当前启动的 Code Integrity 状态。如果尚未处于 Test Signing，
脚本会询问是否执行 `bcdedit /set testsigning on` 并重启；确认后不会继续做半套
安装，重启进入测试模式后需再次运行安装脚本。若 Secure Boot 阻止修改，需要先在
固件设置中关闭 Secure Boot（同时留意 BitLocker 恢复密钥要求）。

## 用户态协议

完整布局见 `include/com_monitor.h`。IOCTL 均使用 `METHOD_BUFFERED`：

| IOCTL | 输入 | 输出 | 行为 |
|---|---|---|---|
| `COM_MONITOR_IOCTL_GET_VERSION` | 无 | `COM_MONITOR_VERSION` | 查询 ABI |
| `COM_MONITOR_IOCTL_ADD_PORT` | `COM_MONITOR_PORT_NAME` | 无 | 添加 COM1–COM256 |
| `COM_MONITOR_IOCTL_REMOVE_PORT` | `COM_MONITOR_PORT_NAME` | 无 | 立即停止产生新事件 |
| `COM_MONITOR_IOCTL_QUERY_PORTS` | 无 | `COM_MONITOR_PORT_LIST` | 查询配置、存在和监控状态 |

示例：

```powershell
com-monitor-client.exe add COM1
com-monitor-client.exe list
com-monitor-client.exe read
com-monitor-client.exe remove COM1
```

`ReadFile` 一次返回一个或多个完整的 8 字节对齐事件帧。每帧以
`COM_MONITOR_EVENT_HEADER` 开头，随后是 `PayloadSize` 字节 payload，再跟零填充。
如果调用者的缓冲区连一条完整帧都放不下，读取返回缓冲区过小。

## 验证建议

1. 名单为空时，在每个 COM 口做正常读写并确认没有事件。
2. 添加/删除 COM1，核对 TX/RX 内容、实际长度和序号。
3. 先添加不存在的 COM 号，再插入、拔出、重插设备。
4. 覆盖多串口、多控制句柄、环形缓冲溢出、4096+ 字节和取消阻塞读取。
5. 验证 LPT、未知 Ports 设备和未配置 COM 始终透明。
6. 在测试机开启 Driver Verifier 的 I/O verification、Force pending I/O、
   IRQL checking、Pool tracking、PnP/Power checks。

## 参考

- [microsoft/windows-drivers-rs](https://github.com/microsoft/windows-drivers-rs)
- [Using Control Device Objects](https://learn.microsoft.com/windows-hardware/drivers/wdf/using-control-device-objects)
- [Installing a Filter Driver](https://learn.microsoft.com/windows-hardware/drivers/install/installing-a-filter-driver)
