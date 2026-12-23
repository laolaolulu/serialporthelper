"""Package the Windows installer for a CNB tag release."""
import os
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

tag = os.environ["CNB_BRANCH"].replace("/", "-").replace("\\", "-")
out = Path("cnb-release")
out.mkdir()
files = [
    "com_tool.inf", "com_tool.sys", "com_tool.cat",
    "com_virtual.inf", "com_virtual.sys", "com_virtual.cat",
    "WDRLocalTestCert.cer", "install.ps1", "uninstall.ps1", "restart-ports.ps1",
    "install.cmd", "uninstall.cmd", "README.md",
]
with ZipFile(out / f"com-tool-windows-x64-{tag}.zip", "x", ZIP_DEFLATED) as archive:
    for name in files:
        source = Path("installer", name)
        if source.is_symlink() or not source.stat().st_size:
            raise SystemExit(f"Invalid installer input: {source}")
        archive.write(source, f"com-tool/{name}")
