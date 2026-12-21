# -*- mode: python ; coding: utf-8 -*-
#
# PyInstaller spec for the portable Simple console executable.
#
# Build:  powershell -ExecutionPolicy Bypass -File build_exe.ps1
import ast
import hashlib
import json
import os
from pathlib import Path
from runpy import run_path

from PyInstaller.utils.win32.versioninfo import (
    FixedFileInfo, StringFileInfo, StringStruct, StringTable, VarFileInfo,
    VarStruct, VSVersionInfo,
)

root = Path(SPECPATH)
firmware_dir = root / 'build' / 'firmware_update'
manifest_path = firmware_dir / 'manifest.json'
if not manifest_path.is_file():
    raise SystemExit('Stage the Rival 3 Leonardo resources first: python tools/stage_firmware_update.py')
manifest_bytes = manifest_path.read_bytes()
manifest = json.loads(manifest_bytes)
flash_module = root / 'core' / 'firmware_update.py'
pin = next((ast.literal_eval(node.value)
            for node in ast.parse(flash_module.read_bytes()).body
            if isinstance(node, ast.Assign)
            and any(isinstance(target, ast.Name) and target.id == '_MANIFEST_SHA256'
                    for target in node.targets)), None)
if hashlib.sha256(manifest_bytes).hexdigest() != pin:
    raise SystemExit('Staged Leonardo manifest does not match the firmware wizard pin.')
firmware_names = {'avrdude.exe', 'avrdude.conf', 'LICENSE.avrdude.txt',
                  'THIRD-PARTY-NOTICES.txt', 'leonardo.hex'}
if (manifest.get('schema_version') != 2 or manifest.get('board') != 'arduino-leonardo'
        or not isinstance(manifest.get('application'), dict)
        or set(manifest.get('files', {})) != firmware_names):
    raise SystemExit('The staged Leonardo resource manifest has an unexpected layout.')
for name in firmware_names:
    path = firmware_dir / name
    if not path.is_file() or hashlib.sha256(path.read_bytes()).hexdigest() != manifest['files'][name]:
        raise SystemExit(f'Staged Leonardo resource is missing or changed: {name}')
firmware_data = [(str(firmware_dir / name), 'firmware_update')
                 for name in sorted(firmware_names | {'manifest.json'})]

version = run_path(str(root / "core" / "__init__.py"))["__version__"]
version_parts = tuple(int(part) for part in version.split("."))
windows_version = (*version_parts, *([0] * (4 - len(version_parts))))
version_info = VSVersionInfo(
    ffi=FixedFileInfo(filevers=windows_version, prodvers=windows_version),
    kids=[
        StringFileInfo([StringTable("040904B0", [
            StringStruct("CompanyName", "Pupue"),
            StringStruct("FileDescription", "Pupue Controller"),
            StringStruct("FileVersion", version),
            StringStruct("InternalName", "Pupue"),
            StringStruct("OriginalFilename", "pupue.exe"),
            StringStruct("ProductName", "Pupue"),
            StringStruct("ProductVersion", version),
        ])]),
        VarFileInfo([VarStruct("Translation", [0x0409, 0x04B0])]),
    ],
)

hiddenimports = ['hid', 'mss.windows']
extra_binaries = []
extra_datas = []
metrics = root / "build" / "firmware-resources.json"
if metrics.is_file():
    extra_datas.append((str(metrics), "."))
if os.environ.get("PUPUE_LOCAL_TRUST"):
    extra_datas.append((os.environ["PUPUE_LOCAL_TRUST"], "."))
extra_datas.append((str(root / "tools" / "verify_local_signature.ps1"), "tools"))
excluded = ['tkinter', '_tkinter', 'PIL.ImageTk', 'PIL._imagingtk']

a = Analysis(
    ['pupue.py'],
    pathex=[],
    binaries=extra_binaries,
    datas=[(str(root / 'packaging' / 'config.json'), '.'), *firmware_data, *extra_datas],
    hiddenimports=hiddenimports,
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=excluded,
    noarchive=False,
    optimize=0,
)
pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    a.binaries,
    a.datas,
    [],
    name='pupue',
    icon=str(root / 'packaging' / 'pupue.ico'),
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    # UPX compression is a common antivirus false-positive trigger; the size
    # saving is not worth a build that Windows Defender quarantines.
    upx=False,
    upx_exclude=[],
    runtime_tmpdir=None,
    console=True,
    version=version_info,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
)
