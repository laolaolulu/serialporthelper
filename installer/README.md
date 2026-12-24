# laolaolulu.serialport 驱动安装包

此目录是可发布的统一 Windows x64 驱动包，包含：

- `com_tool.sys`、`com_tool.inf`、`com_tool.cat`：Ports 类上层过滤器和虚拟串口根总线（`ROOT\COMVIRTUAL_BUS`）；
- `com_virtual.sys`、`com_virtual.inf`、`com_virtual.cat`：虚拟串口 Ports 类功能驱动；
- `WDRLocalTestCert.cer`：测试签名对应的公开证书（不含私钥）；
- `install.cmd`、`install.ps1`、`uninstall.cmd`、`uninstall.ps1`：一键提权完成整套安装或卸载；
- `prepare-sdk-assets.ps1`、`package-release.ps1`：同步 SDK 内置资源与生成发布压缩包。

## 常用命令（管理员 PowerShell）

```powershell
.\install.ps1
.\install.ps1 -ForceReinstall
.\install.ps1 -RestartPorts
.\install.ps1 -ValidateOnly
.\uninstall.ps1
.\uninstall.ps1 -RestartPorts
```

同步驱动与安装脚本到两套 SDK（`driver\sign-test.ps1` 默认会自动调用）：

```powershell
.\prepare-sdk-assets.ps1
```

生成不包含私钥的发布压缩包：

```powershell
.\package-release.ps1
```

## 安装流程

运行 `install.cmd`（或 `install.ps1`），脚本按以下顺序执行：

1. **校验驱动包与签名**：要求 `com_tool.cat` 与 `com_virtual.cat` 均具有效签名。若两个目录均通过 `Microsoft Windows Hardware Compatibility Publisher` 正式签名验证，则跳过测试模式检查；否则按测试签名包处理，校验 `WDRLocalTestCert.cer`（`CN=WDRLocalTestCert`）与两个目录签名指纹一致。未签名、混签或证书不匹配时立即停止。
2. **检查本机是否已安装驱动**：交互模式下（未指定 `-ForceReinstall`、`-ResumeInstall`、`-NonInteractive`），若检测到本机已有完整安装、待重启安装或残留的不完整状态，会提示并询问 `是否卸载并重新安装驱动？[y/N]`。确认后自动切换为强制重装；拒绝则保留现状或取消安装。
3. **测试模式检查与重启续装**：测试签名驱动会通过 `NtQuerySystemInformation` 检查本次启动是否已处于测试签名模式。若未进入测试模式：
   - 交互模式下会提醒风险与 BitLocker 恢复密钥，询问是否启用测试签名并安排重启续装；
   - 同意后将安装包暂存到 `C:\Program Files\SerialPortHelper-<32位GUID>`，写入 `HKLM\...\RunOnce\SerialPortHelperResume`，并执行 `bcdedit /set {current} testsigning on`（失败时自动回滚）；
   - 询问是否立即重启；重启后登录管理员账户确认提权即可自动续装并清理暂存目录。
4. **导入证书、清理旧版并安装**：测试包导入公开证书到 `LocalMachine\Root` 与 `LocalMachine\TrustedPublisher`；如需重装会先调用 `uninstall.ps1 -NonInteractive` 清理旧版，再暂存 `com_virtual.inf` / `com_tool.inf`、创建 `ROOT\COMVIRTUAL_BUS` 根总线并注册 Ports `UpperFilters`。安装失败时自动回滚卸载。
5. **需要重启时的处理**：交互模式下凡返回退出码 `3010`（包括重装前卸载旧驱动需重启、端口更新需重启或待重启状态），都会询问 `是否现在重启 Windows？[y/N]`，确认后立即重启。

### 退出码

- `0`：安装成功，或本机已完整安装且用户选择保留现状。
- `1223`：用户取消安装或取消启用测试签名。
- `3010`：需要重启 Windows 以完成驱动更新、旧版卸载释放或进入测试模式。
- `3011`：`-NonInteractive` 静默模式下需要测试模式，或重启续装后仍未进入测试模式（不会循环自动重启）。

## 卸载与恢复正常模式

运行 `uninstall.cmd`（或 `uninstall.ps1`），脚本会彻底清理以下内容：

- 所有动态创建的虚拟串口（`COMVIRTUAL\PORT*`）与根总线设备（`ROOT\COMVIRTUAL_BUS*`、`ROOT\COM-TOOL_VIRTUAL_SERIAL_BUS*`）；
- Ports 类 `UpperFilters` 中的 `com-tool` 条目；
- Driver Store 中的 `com_virtual.inf` 与 `com_tool.inf` 驱动包；
- `com-virtual` 与 `com-tool` Windows 服务；
- SDK 登记的 `ComDB` 端口占号、`ComDbClaims` 键值及变空的 `HKLM:\SOFTWARE\laolaolulu.serialport` 父键；
- 交互卸载时额外清理：`RunOnce\SerialPortHelperResume`、所有孤立的 `Program Files\SerialPortHelper-*` 暂存目录，以及 `LocalMachine\Root` 和 `LocalMachine\TrustedPublisher` 中的 `CN=WDRLocalTestCert` 测试证书。

卸载完成后（交互模式）：
- 若本次启动处于测试签名模式，会询问 `是否立即重启 Windows 并恢复正常模式？[y/N]`；输入 `Y` 将执行 `bcdedit /set {current} testsigning off` 并立即重启，输入 `N` 则保留测试签名设置（若卸载本身仍需重启，会再询问是否现在重启）。
- 其他驱动仍依赖测试签名时请选择 `N`。
- `-NonInteractive`（自动重装及回滚调用）不会修改启动配置、不删除测试证书也不重启。
