#!/usr/bin/env python3
"""Genera target/dist/Vectorio-<versión>-<arquitectura>.dmg con la edición SwiftUI."""

import importlib.util
from pathlib import Path
import platform
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("install_macos", HERE / "install-macos.py")
installer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(installer)


def main():
    if sys.platform != "darwin":
        sys.exit("El instalador .dmg solo se genera en macOS.")
    env = installer.build_env()
    dist = installer.TARGET / "dist"
    dist.mkdir(parents=True, exist_ok=True)
    dmg = dist / f"Vectorio-{installer.project_version()}-{platform.machine()}.dmg"
    with installer.build_lock(), tempfile.TemporaryDirectory(prefix="vectorio-dmg-", dir=dist) as temporary:
        bundle = installer.build_native(env)
        root = Path(temporary) / "Vectorio"
        root.mkdir()
        installer.write_native_bundle(root / "Vectorio.app", bundle, env)
        (root / "Applications").symlink_to("/Applications")
        staged_image = Path(temporary) / dmg.name
        installer.run(["/usr/bin/hdiutil", "create", "-volname", "Vectorio", "-srcfolder", root,
                       "-fs", "HFS+", "-format", "UDZO", staged_image], env)
        installer.run(["/usr/bin/hdiutil", "verify", staged_image], env)
        staged_image.replace(dmg)
    print(f"Instalador listo: {dmg}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"No se ha generado el instalador: {error}", file=sys.stderr)
        sys.exit(1)
