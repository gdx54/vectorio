#!/usr/bin/env python3
"""Compila el puente Rust para el Mac local y genera el módulo Swift de UniFFI."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
GENERATED = ROOT / "macos/VectorioApp/Bridge/Generated"


def main():
    env = os.environ.copy()
    env["PATH"] = os.pathsep.join(
        ["/opt/homebrew/opt/rustup/bin", str(Path.home() / ".cargo/bin"), env.get("PATH", "")]
    )
    cargo = shutil.which("cargo", path=env["PATH"])
    if cargo is None:
        raise SystemExit("No se encuentra Cargo.")

    def run(*args, capture=False, build_env=None):
        return subprocess.run(
            [cargo, *args], cwd=ROOT, env=build_env or env, check=True,
            text=True, stdout=subprocess.PIPE if capture else None,
        ).stdout

    # Xcode enlaza esta ubicación independientemente del target-dir del usuario.
    build_env = {
        **env,
        "CARGO_TARGET_DIR": str(ROOT / "target/macos-ffi"),
        "MACOSX_DEPLOYMENT_TARGET": "26.0",
    }
    messages = run("build", "--locked", "--release", "-p", "vectorio-ffi", "--lib",
                   "--message-format=json", capture=True, build_env=build_env)
    library = next(
        Path(filename)
        for line in messages.splitlines() if line.startswith("{")
        for entry in [json.loads(line)] if entry["reason"] == "compiler-artifact"
        for filename in entry["filenames"] if Path(filename).name == "libvectorio_ffi.a"
    )

    GENERATED.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="vectorio-bindings-") as stage:
        # --library extrae los metadatos de los proc-macros del binario.
        run("run", "--locked", "-p", "vectorio-ffi", "--features", "bindgen",
            "--bin", "vectorio-bindgen", "--", "generate", "--library", str(library),
            "--language", "swift", "--out-dir", stage, "--no-format")
        GENERATED.mkdir(exist_ok=True)
        for name in ("VectorioBridge.swift", "VectorioBridgeFFI.h", "VectorioBridgeFFI.modulemap"):
            shutil.copyfile(Path(stage) / name, GENERATED / name)
        shutil.copyfile(library, GENERATED / library.name)
    print(f"Puente y bindings generados en {GENERATED.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
