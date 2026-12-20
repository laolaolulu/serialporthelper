# laolaolulu.serialport 驱动安装包

此目录是可发布的统一 Windows x64 驱动包，包含：

- 根目录下的 `com_tool.*`：Ports 类上层过滤器和虚拟串口根总线；
- 根目录下的 `com_virtual.*`：虚拟串口 Ports 类功能驱动；
- `install.cmd`、`uninstall.cmd`：一次提权完成整套安装或卸载。

管理员 PowerShell：

```powershell
.\install.ps1
.\install.ps1 -ForceReinstall
.\install.ps1 -RestartPorts
.\install.ps1 -ValidateOnly
.\uninstall.ps1 -RestartPorts
```

生成不包含私钥的发布压缩包：

```powershell
.\package-release.ps1
```

完整安装已存在时安装脚本为幂等操作。发现部分安装或指定 `-ForceReinstall` 时，会先全量
卸载再按 monitor、虚拟端口包、虚拟总线的顺序安装。安装失败会尝试全量清理。

安装器要求两个 CAT 使用同一签名证书，并验证 `WDRLocalTestCert.cer` 与签名者一致。
证书不受信任时只导入该公共证书。`driver\sign-test.ps1` 会按照
`windows-drivers-rs` 的约定，在当前用户的 `WDRTestCertStore` 中自动创建或复用
`WDRLocalTestCert`；私钥不会复制到本目录或发布包。测试驱动要求 Windows 已在
Test Signing 模式启动；退出码 `3010` 表示需要重启。

## 首次安装

运行 install.cmd。两个目录均通过 Microsoft Windows Hardware Compatibility Publisher 签名验证时跳过测试模式检查。测试包先检查本次启动状态，再导入测试证书和安装驱动。未签名、混签或证书不匹配时停止。

测试模式未生效时，分别确认启用和重启，默认均为否。同意后会暂存安装包并注册一次性续装。重启后用管理员账户登录并确认提权。如果没有出现窗口，请再次运行 install.cmd。启用测试签名会放宽系统签名限制，仅用于测试设备。

- 1223 表示取消启用。
- 3010 表示需要重启。若仅完成启动设置，重启后必须再次运行安装程序。
- 3011 表示非交互安装需要测试模式。显式 -NonInteractive 不修改启动项或重启。

## 卸载与恢复正常模式

运行 uninstall.cmd。卸载完成后，若本次启动处于测试签名模式，脚本会询问是否关闭测试签名。确认后可立即重启或稍后手动重启，重启后恢复正常模式。其他驱动仍需测试签名时请选择 N。非交互卸载、自动重装及回滚不会修改启动设置。
