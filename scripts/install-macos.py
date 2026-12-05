#!/usr/bin/env python3
"""Compila e instala la aplicación SwiftUI de Vectorio en macOS."""

import argparse
from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile

PROJECT = Path(__file__).resolve().parent.parent
TARGET = PROJECT / "target"
BUNDLE_ID = "io.vectorio.mac"


def build_env():
    env = os.environ.copy()
    env["PATH"] = os.pathsep.join([
        "/opt/homebrew/opt/rustup/bin", "/opt/homebrew/bin", "/usr/local/bin",
        str(Path.home() / ".cargo/bin"), env.get("PATH", "/usr/bin:/bin"),
    ])
    return env


def run(command, env):
    subprocess.run([str(arg) for arg in command], cwd=PROJECT, env=env, check=True)


@contextmanager
def build_lock():
    TARGET.mkdir(exist_ok=True)
    with (TARGET / "macos-install.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


def project_version():
    manifest = (PROJECT / "Cargo.toml").read_text().split("[workspace.package]", 1)[1]
    return re.search(r'(?m)^version\s*=\s*"([^"]+)"', manifest).group(1)


def fingerprint():
    digest = hashlib.sha256()
    paths = [PROJECT / "Cargo.toml", PROJECT / "Cargo.lock", PROJECT / "macos/project.yml"]
    for folder in ("crates/vectorio-core", "crates/vectorio-engine", "crates/vectorio-ffi",
                   "scripts", "packaging/macos", "macos/VectorioApp", "macos/VectorioTests"):
        paths.extend(p for p in (PROJECT / folder).rglob("*")
                     if p.is_file() and not {"__pycache__", "Generated", "target"}.intersection(p.parts)
                     and p.name != ".DS_Store")
    for path in sorted(paths):
        digest.update(str(path.relative_to(PROJECT)).encode())
        digest.update(b"\0")
        digest.update(path.read_bytes())
    return digest.hexdigest()


def build_native(env):
    for tool in ("cargo", "xcodegen", "xcodebuild"):
        if shutil.which(tool, path=env["PATH"]) is None:
            raise RuntimeError(f"No se encuentra {tool}.")
    run([sys.executable, PROJECT / "scripts/build-rust-ffi.py"], env)
    run(["xcodegen", "generate", "--spec", PROJECT / "macos/project.yml"], env)
    version = project_version()
    run(["xcodebuild", "-project", PROJECT / "macos/Vectorio.xcodeproj", "-scheme", "Vectorio",
         "-configuration", "Release", "-destination", f"platform=macOS,arch={platform.machine()}",
         f"MARKETING_VERSION={version}", f"CURRENT_PROJECT_VERSION={version}", "CODE_SIGNING_ALLOWED=NO",
         "build"], env)
    return TARGET / "macos/Release/Vectorio.app"


def write_native_bundle(stage, source, env, stamp=None):
    """Copia y verifica todos los recursos del bundle antes de instalarlo o empaquetarlo."""
    shutil.copytree(source, stage, symlinks=True)
    contents = stage / "Contents"
    resources = contents / "Resources"
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    if (info.get("CFBundleIdentifier") != BUNDLE_ID
            or info.get("CFBundleExecutable") != "Vectorio"
            or not (contents / "MacOS/Vectorio").is_file()
            or not (resources / "default.metallib").is_file()
            or not all((resources / lang / "Localizable.strings").is_file() for lang in ("es.lproj", "en.lproj"))):
        raise ValueError("El origen no contiene el bundle SwiftUI completo de Vectorio.")
    info["CFBundleShortVersionString"] = project_version()
    info["CFBundleVersion"] = project_version()
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    shutil.copy2(PROJECT / "packaging/macos/VOLUMETRIC_NOTICES.txt",
                 resources / "VOLUMETRIC_NOTICES.txt")
    if stamp:
        (resources / "build.json").write_text(json.dumps(stamp, indent=2) + "\n")
    for library in (contents / "MacOS").glob("*.dylib"):
        run(["/usr/bin/codesign", "--force", "--sign", "-", library], env)
    run(["/usr/bin/codesign", "--force", "--sign", "-", stage], env)
    run(["/usr/bin/codesign", "--verify", "--deep", "--strict", stage], env)


def installed_executable(destination):
    if not destination.exists():
        return None
    info = plistlib.loads((destination / "Contents/Info.plist").read_bytes())
    if info.get("CFBundleIdentifier") != BUNDLE_ID:
        raise RuntimeError("La aplicación de destino no es esta instalación de Vectorio.")
    return info.get("CFBundleExecutable")


def is_current(destination, stamp, env):
    try:
        previous = json.loads((destination / "Contents/Resources/build.json").read_text())
    except (OSError, ValueError):
        return False
    if previous != stamp or installed_executable(destination) != "Vectorio":
        return False
    return subprocess.run(
        ["/usr/bin/codesign", "--verify", "--deep", "--strict", destination],
        env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    ).returncode == 0


def install(destination, if_needed, source):
    destination = destination.expanduser().absolute()
    installed_executable(destination)
    env = build_env()
    stamp = {"source_hash": fingerprint(), "version": project_version(), "arch": platform.machine()}
    if if_needed and is_current(destination, stamp, env):
        print(f"Vectorio ya está actualizado: {destination}")
        return
    if source is None:
        source = build_native(env)
    else:
        source = source.expanduser().resolve()
        stamp = None
    if destination.resolve() == source.resolve():
        raise ValueError("Indica el bundle compilado por Xcode como origen.")

    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".Vectorio-stage-", dir=destination.parent) as temporary:
        stage = Path(temporary) / "Vectorio.app"
        write_native_bundle(stage, source, env, stamp)
        backup = Path(temporary) / "previous.app"
        if destination.exists():
            destination.rename(backup)
        try:
            stage.rename(destination)
        except BaseException:
            if backup.exists():
                backup.rename(destination)
            raise
    print(f"Vectorio instalado y actualizado: {destination}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--destination", type=Path, default=Path("/Applications/Vectorio.app"))
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--if-needed", action="store_true", help="Omite el build si está instalada la misma compilación.")
    mode.add_argument("--native-bundle", type=Path, help="Instala un bundle compilado por Xcode.")
    arguments = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Este instalador es para macOS.")
    with build_lock():
        install(arguments.destination, arguments.if_needed, arguments.native_bundle)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"No se ha actualizado Vectorio: {error}", file=sys.stderr)
        sys.exit(1)
