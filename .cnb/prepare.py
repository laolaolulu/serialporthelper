"""Prepare a disposable CNB tag checkout for both SDK builds."""
import os
import re
import shutil
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

tag = os.environ["CNB_BRANCH"]
if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?", tag):
    raise SystemExit("Expected a vX.Y.Z release tag")
version = tag[1:]
out = Path("cnb-release")
out.mkdir()
assets = [
    "com_tool.inf", "com_tool.sys", "com_tool.cat",
    "com_virtual.inf", "com_virtual.sys", "com_virtual.cat",
    "WDRLocalTestCert.cer", "install.ps1", "uninstall.ps1", "restart-ports.ps1",
]
with ZipFile(out / f"com-tool-windows-x64-{tag}.zip", "x", ZIP_DEFLATED) as archive:
    for name in assets + ["install.cmd", "uninstall.cmd", "README.md"]:
        source = Path("installer", name)
        if source.is_symlink() or not source.stat().st_size:
            raise SystemExit(f"Invalid installer input: {source}")
        archive.write(source, f"com-tool/{name}")
        if name in assets:
            for folder in ("sdk-rust/assets", "sdk-net/DriverAssets"):
                shutil.copyfile(source, Path(folder, name))

manifest = Path("sdk-rust/Cargo.toml")
data, count = re.subn(r'(?m)^version = "[^"]+"$', f'version = "{version}"',
                      manifest.read_text(encoding="utf8"))
if count != 1:
    raise SystemExit("Expected one Rust package version")
manifest.write_text(data, encoding="utf8")
Path(".cnb/version").write_text(version, encoding="ascii")
