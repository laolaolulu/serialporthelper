"""Package or fetch the Windows installer archive for a CNB tag release."""
import os
import time
import urllib.error
import urllib.request
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

tag = os.environ["CNB_BRANCH"].replace("/", "-").replace("\\", "-")
out = Path("cnb-release")
out.mkdir(exist_ok=True)
archive_name = f"com-tool-windows-x64-{tag}.zip"
archive_path = out / archive_name

files = [
    "com_tool.inf", "com_tool.sys", "com_tool.cat",
    "com_virtual.inf", "com_virtual.sys", "com_virtual.cat",
    "WDRLocalTestCert.cer", "install.ps1", "uninstall.ps1",
    "install.cmd", "uninstall.cmd", "README.md",
]

if all(Path("installer", name).is_file() for name in files):
    with ZipFile(archive_path, "x", ZIP_DEFLATED) as archive:
        for name in files:
            source = Path("installer", name)
            if source.is_symlink() or not source.stat().st_size:
                raise SystemExit(f"Invalid installer input: {source}")
            archive.write(source, f"com-tool/{name}")
else:
    repo = os.environ.get("GITHUB_REPO", "laolaolulu/serialporthelper")
    url = f"https://github.com/{repo}/releases/download/{tag}/{archive_name}"
    last_error = None
    for attempt in range(1, 21):
        print(f"[{attempt}/20] Downloading {url}", flush=True)
        try:
            with urllib.request.urlopen(url, timeout=60) as response:
                archive_path.write_bytes(response.read())
            if archive_path.stat().st_size == 0:
                raise RuntimeError("Downloaded archive is empty")
            print(f"Downloaded {archive_path} ({archive_path.stat().st_size} bytes)", flush=True)
            last_error = None
            break
        except (urllib.error.URLError, RuntimeError) as exc:
            last_error = exc
            print(f"Attempt {attempt} failed: {exc}", flush=True)
            if attempt < 20:
                time.sleep(15)
    if last_error is not None:
        raise SystemExit(f"Failed to download {url}: {last_error}")
