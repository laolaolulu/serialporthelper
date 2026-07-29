# com-tool unified driver installer

此目录是可发布的统一 Windows x64 驱动包，包含：

- 根目录下的 `com_tool.*`：Ports 类上层过滤器和虚拟串口根总线；
- 根目录下的 `com_virtual.*`：虚拟串口 Ports 类功能驱动；
- `include`、`docs`：虚拟串口控制 ABI 和协议；
- `install.cmd`、`uninstall.cmd`：一次提权完成整套安装或卸载。

管理员 PowerShell：

```powershell
.\install.ps1
.\install.ps1 -ForceReinstall
.\install.ps1 -RestartPorts
.\install.ps1 -ValidateOnly
.\uninstall.ps1 -RestartPorts
```

生成不包含 PFX 私钥的发布压缩包：

```powershell
.\package-release.ps1
```

完整安装已存在时安装脚本为幂等操作。发现部分安装或指定 `-ForceReinstall` 时，会先全量
卸载再按 monitor、虚拟端口包、虚拟总线的顺序安装。安装失败会尝试全量清理。

安装器要求三个 CAT 使用同一签名证书，并验证 `driver-test.cer` 与签名者一致。证书不受
信任时只导入该公共证书。固定测试 PFX、`create-test-certificate.ps1` 和
thumbprint 位于本目录，仅供本地测试签名使用；PFX 密码不写入脚本或发布包。
SDK 资源准备脚本也会拒绝复制 PFX。测试驱动要求 Windows 已在
Test Signing 模式启动；退出码 `3010` 表示需要重启。
