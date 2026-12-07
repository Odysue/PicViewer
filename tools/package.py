#!/usr/bin/env python3
"""Cross-platform packager for Pic OCR Viewer.

Produces a self-contained, fully-offline install bundle for the current
platform. The bundle always contains: the release binary, ONNX Runtime shared
library, and the PP-OCRv5 model set. Optionally a native installer is built:

  Windows : EXE installer via Inno Setup (preferred) / MSI via WiX + portable ZIP
  macOS   : .app bundle + DMG (if hdiutil available) + tar.gz
  Linux   : .deb (if dpkg-deb available) + tar.gz

Usage:
  python tools/package.py [--release-dir DIR] [--skip-downloads] [--out DIR]

"Multi-platform sync" is handled by tools/package_all.py / CI matrix; this
script owns exactly one platform and is safe to run on each target machine.
"""

import argparse
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
APP_NAME = "Pic OCR Viewer"
APP_ID = "pic-ocr-viewer"
VERSION = "0.1.2"


def run(*cmd, **kwargs):
    print("+", " ".join(str(c) for c in cmd), flush=True)
    return subprocess.run([str(c) for c in cmd], check=True, **kwargs)


def platform_key():
    system = platform.system().lower()
    machine = platform.machine().lower()
    arch = "x64" if machine in ("x86_64", "amd64") else machine
    return f"{system}-{arch}"


def cargo_target_dir(release_dir):
    return os.path.abspath(release_dir or os.path.join(ROOT, "target", "release"))


def prepare_payload(release_dir, skip_downloads):
    """Create a staging directory with everything needed to run offline."""
    bin_dir = cargo_target_dir(release_dir)
    if not os.path.isdir(bin_dir):
        raise SystemExit(f"Release directory not found: {bin_dir}\nRun: cargo build --release")

    staging = os.path.join(ROOT, "target", "package", "payload")
    if os.path.isdir(staging):
        shutil.rmtree(staging)
    os.makedirs(staging, exist_ok=True)

    exe_name = "pic-ocr-viewer.exe" if platform.system() == "Windows" else "pic-ocr-viewer"
    exe = os.path.join(bin_dir, exe_name)
    if not os.path.isfile(exe):
        raise SystemExit(f"Binary not found: {exe}")
    shutil.copy2(exe, os.path.join(staging, exe_name))

    # ONNX Runtime shared library (fetched by fetch-runtime).
    dll_name = "onnxruntime.dll" if platform.system() == "Windows" else (
        "libonnxruntime.dylib" if platform.system() == "Darwin" else "libonnxruntime.so"
    )
    candidate = os.path.join(bin_dir, dll_name)
    if os.path.isfile(candidate):
        shutil.copy2(candidate, os.path.join(staging, dll_name))
    else:
        print(f"WARNING: {dll_name} not found in {bin_dir}; OCR will not work until it is copied.")

    # Models (fetch-models writes to a local models/ dir when given a path).
    models_src = None
    for path in (os.path.join(bin_dir, "models"), os.path.join(ROOT, "models")):
        if os.path.isdir(path):
            models_src = path
            break
    if models_src:
        shutil.copytree(models_src, os.path.join(staging, "models"), dirs_exist_ok=True)
    else:
        print("WARNING: models/ not found; OCR will not work until models are prepared.")

    # Icon and docs.
    shutil.copy2(os.path.join(ROOT, "assets", "app.ico"), os.path.join(staging, "app.ico"))
    return staging, bin_dir, exe_name


def make_zip(staging, out_dir, key):
    archive = os.path.join(out_dir, f"{APP_ID}-{VERSION}-{key}-portable.zip")
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for folder, _, files in os.walk(staging):
            for name in files:
                full = os.path.join(folder, name)
                zf.write(full, os.path.relpath(full, staging))
    print("Created", archive)
    return archive


def make_targz(staging, out_dir, key):
    archive = os.path.join(out_dir, f"{APP_ID}-{VERSION}-{key}-portable.tar.gz")
    with tarfile.open(archive, "w:gz") as tf:
        for name in os.listdir(staging):
            tf.add(os.path.join(staging, name), arcname=name)
    print("Created", archive)
    return archive


def make_msi(staging, out_dir, key):
    """Build an MSI with WiX v6 if the `wix` CLI is available."""
    if not shutil.which("wix"):
        print("WiX CLI not found; skipping MSI (portable ZIP still produced).")
        return None
    wix_dir = os.path.join(ROOT, "target", "package", "wix")
    if os.path.isdir(wix_dir):
        shutil.rmtree(wix_dir)
    os.makedirs(wix_dir, exist_ok=True)

    # Copy payload into WiX harvest source.
    harvest = os.path.join(wix_dir, "payload")
    shutil.copytree(staging, harvest)

    wxs = os.path.join(wix_dir, "Product.wxs")
    with open(wxs, "w", encoding="utf-8") as f:
        f.write(f'''<?xml version="1.0" encoding="UTF-8"?>
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs"
     xmlns:ui="http://wixtoolset.org/schemas/v4/wxs/ui">
  <Package Name="{APP_NAME}" Version="{VERSION}.0" Manufacturer="Pic OCR Viewer"
           UpgradeCode="8f3a1c2e-5b7d-4a90-9e11-6d2f4b8c0a77" Scope="perUserOrMachine">
    <MajorUpgrade DowngradeErrorMessage="A newer version is already installed." />
    <MediaTemplate EmbedCab="yes" />

    <!-- InstallDir wizard: lets the user choose / change the install path. -->
    <ui:WixUI Id="WixUI_InstallDir" InstallDirectory="INSTALLFOLDER" />

    <StandardDirectory Id="ProgramFiles6432Folder">
      <Directory Id="INSTALLFOLDER" Name="{APP_NAME}" />
    </StandardDirectory>
    <StandardDirectory Id="ProgramMenuFolder">
      <Directory Id="APPLICATIONMENUDIRECTORY" Name="{APP_NAME}" />
    </StandardDirectory>
    <StandardDirectory Id="DesktopFolder" />

    <DirectoryRef Id="INSTALLFOLDER">
      <Component Id="MainExecutable" Guid="1a2b3c4d-0001-4000-8000-000000000001">
        <File Id="Exe" Source="payload/pic-ocr-viewer.exe" KeyPath="yes" />
        <Shortcut Id="StartMenuShortcut" Directory="APPLICATIONMENUDIRECTORY"
                  Name="{APP_NAME}" Target="[INSTALLFOLDER]pic-ocr-viewer.exe" />
        <Shortcut Id="DesktopShortcut" Directory="DesktopFolder"
                  Name="{APP_NAME}" Target="[INSTALLFOLDER]pic-ocr-viewer.exe" />
        <RegistryValue Root="HKCU" Key="Software\\{APP_ID}" Name="InstallPath"
                       Value="[INSTALLFOLDER]" Type="string" />
      </Component>
      <Component Id="RuntimeLibrary" Guid="1a2b3c4d-0002-4000-8000-000000000002">
        <File Id="OrtDll" Source="payload/onnxruntime.dll" KeyPath="yes" />
      </Component>
      <!-- 关键修复：模型必须位于 INSTALLFOLDER/models 子目录，
           程序才会优先用安装目录的模型，而不是回退到 AppData。 -->
      <Directory Id="MODELSDIR" Name="models" />
    </DirectoryRef>

    <ComponentGroup Id="ModelFiles" Directory="MODELSDIR">
      <Files Include="payload/models/**" />
    </ComponentGroup>

    <Feature Id="Main" Title="{APP_NAME}" Level="1">
      <ComponentRef Id="MainExecutable" />
      <ComponentRef Id="RuntimeLibrary" />
      <ComponentGroupRef Id="ModelFiles" />
    </Feature>
  </Package>
</Wix>''')

    msi = os.path.join(out_dir, f"{APP_ID}-{VERSION}-{key}-setup.msi")
    try:
        run("wix", "build", wxs, "-out", msi, "-b", wix_dir,
            "-ext", "WixToolset.UI.wixext")
    except (subprocess.CalledProcessError, FileNotFoundError) as error:
        print(f"WiX build failed: {error}; skipping MSI.")
        return None
    print("Created", msi)
    return msi


def find_iscc():
    """Locate Inno Setup's ISCC.exe (PATH, local vendor dir, or standard install)."""
    candidates = [shutil.which("ISCC"), shutil.which("iscc")]
    local = os.path.join(ROOT, "tools", "vendor", "inno", "ISCC.exe")
    candidates.append(local if os.path.isfile(local) else None)
    for base in (os.environ.get("ProgramFiles(x86)", ""), os.environ.get("ProgramFiles", "")):
        if base:
            for version in ("Inno Setup 7", "Inno Setup 6", "Inno Setup 5"):
                candidates.append(os.path.join(base, version, "ISCC.exe"))
    for candidate in candidates:
        if candidate and os.path.isfile(candidate):
            return candidate
    return None


def make_inno_setup(staging, out_dir, key):
    """Build an EXE installer with Inno Setup when ISCC.exe is available."""
    iscc = find_iscc()
    if not iscc:
        print("Inno Setup (ISCC.exe) not found; skipping EXE installer. "
              "Install Inno Setup 6 and/or place ISCC.exe at tools/vendor/inno/ISCC.exe.")
        return None

    inno_dir = os.path.join(ROOT, "target", "package", "inno")
    if os.path.isdir(inno_dir):
        shutil.rmtree(inno_dir)
    os.makedirs(inno_dir, exist_ok=True)
    shutil.copytree(staging, os.path.join(inno_dir, "payload"))

    # OutputBaseFilename in the .iss already includes the version; place output in out_dir.
    iss_src = os.path.join(ROOT, "tools", "installer.iss")
    iss = os.path.join(inno_dir, "installer.iss")
    shutil.copy2(iss_src, iss)

    try:
        run(iscc, iss, "/Qp", f"/O{out_dir}", f"/Fpic-ocr-viewer-{VERSION}-{key}-setup")
    except (subprocess.CalledProcessError, FileNotFoundError) as error:
        print(f"Inno Setup build failed: {error}; skipping EXE installer.")
        return None

    installer = os.path.join(out_dir, f"pic-ocr-viewer-{VERSION}-{key}-setup.exe")
    print("Created", installer)
    return installer if os.path.isfile(installer) else None


def make_app_and_dmg(staging, out_dir, key):
    """Build a macOS .app bundle and a DMG when running on macOS."""
    if platform.system() != "Darwin":
        return []
    app = os.path.join(out_dir, f"{APP_NAME}.app")
    contents = os.path.join(app, "Contents")
    macos = os.path.join(contents, "MacOS")
    resources = os.path.join(contents, "Resources")
    os.makedirs(macos, exist_ok=True)
    os.makedirs(resources, exist_ok=True)
    shutil.copy2(os.path.join(staging, "pic-ocr-viewer"), os.path.join(macos, APP_ID))
    os.chmod(os.path.join(macos, APP_ID), 0o755)
    if os.path.isfile(os.path.join(staging, "libonnxruntime.dylib")):
        shutil.copy2(os.path.join(staging, "libonnxruntime.dylib"), resources)
    shutil.copytree(os.path.join(staging, "models"), os.path.join(resources, "models"), dirs_exist_ok=True)
    with open(os.path.join(contents, "Info.plist"), "w", encoding="utf-8") as f:
        f.write(f'''<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>{APP_NAME}</string>
  <key>CFBundleIdentifier</key><string>com.picocrviewer.app</string>
  <key>CFBundleVersion</key><string>{VERSION}</string>
  <key>CFBundleExecutable</key><string>{APP_ID}</string>
  <key>CFBundleIconFile</key><string>app.icns</string>
</dict></plist>''')
    print("Created", app)
    results = [app]
    dmg = os.path.join(out_dir, f"{APP_ID}-{VERSION}-{key}-setup.dmg")
    try:
        run("hdiutil", "create", "-volname", APP_NAME, "-srcfolder", app, "-ov", dmg)
        results.append(dmg)
    except (subprocess.CalledProcessError, FileNotFoundError):
        print("hdiutil not available; skipping DMG.")
    return results


def make_deb(staging, out_dir, key):
    """Build a .deb package when dpkg-deb is available."""
    if not shutil.which("dpkg-deb"):
        print("dpkg-deb not found; skipping DEB.")
        return None
    root = os.path.join(ROOT, "target", "package", "deb")
    if os.path.isdir(root):
        shutil.rmtree(root)
    install_dir = os.path.join(root, "usr", "share", APP_ID)
    bin_dir = os.path.join(root, "usr", "bin")
    os.makedirs(install_dir, exist_ok=True)
    os.makedirs(bin_dir, exist_ok=True)
    for name in os.listdir(staging):
        src = os.path.join(staging, name)
        if os.path.isdir(src):
            shutil.copytree(src, os.path.join(install_dir, name))
        else:
            shutil.copy2(src, os.path.join(install_dir, name))
    launcher = os.path.join(bin_dir, APP_ID)
    with open(launcher, "w", encoding="utf-8") as f:
        f.write(f"""#!/bin/sh
exec /usr/share/{APP_ID}/pic-ocr-viewer "$@"
""")
    os.chmod(launcher, 0o755)
    control_dir = os.path.join(root, "DEBIAN")
    os.makedirs(control_dir, exist_ok=True)
    with open(os.path.join(control_dir, "control"), "w", encoding="utf-8") as f:
        f.write(f"""Package: {APP_ID}
Version: {VERSION}
Section: graphics
Priority: optional
Architecture: amd64
Maintainer: Pic OCR Viewer
Description: Offline image viewer with built-in OCR
""")
    deb = os.path.join(out_dir, f"{APP_ID}-{VERSION}-{key}-setup.deb")
    run("dpkg-deb", "--build", root, deb)
    print("Created", deb)
    return deb


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release-dir", help="Cargo release output directory")
    parser.add_argument("--skip-downloads", action="store_true",
                        help="Assume ONNX Runtime and models are already present")
    parser.add_argument("--out", help="Output directory for installers")
    args = parser.parse_args()

    key = platform_key()
    out_dir = os.path.abspath(args.out or os.path.join(ROOT, "dist", key))
    os.makedirs(out_dir, exist_ok=True)

    staging, bin_dir, exe_name = prepare_payload(args.release_dir, args.skip_downloads)

    if platform.system() == "Windows":
        make_zip(staging, out_dir, key)
        make_inno_setup(staging, out_dir, key)   # 首选：可选择安装路径的 EXE 安装器
        make_msi(staging, out_dir, key)          # 兼容：企业部署用 MSI
    elif platform.system() == "Darwin":
        make_app_and_dmg(staging, out_dir, key)
        make_targz(staging, out_dir, key)
    else:
        make_targz(staging, out_dir, key)
        make_deb(staging, out_dir, key)

    print(f"\nAll artifacts written to {out_dir}")


if __name__ == "__main__":
    main()
