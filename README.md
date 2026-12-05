# Vectorio

A native macOS app for creating vector drawings for pen plotters. SwiftUI and Metal provide the interface, and Rust handles the drawing and plotting.

![Vectorio · Relief](assets/branding/vectorio-icon.png)

Five workspaces share a single document:

- **Design**: single-line text, shapes, freehand drawing, layers, and independent inks.
- **Scenes**: generators with reproducible seeds, locked parameters, ink sets, and live previews.
- **Photo**: image adjustments, vectorization, and live photos that can be edited after placement.
- **3D Model**: OBJ/STL models, composable rendering passes, shadows, reading maps, optical mixing, isolines, perspective, and multiview sheets. 3D objects retain their editable recipes.
- **Output**: paths grouped by ink, simulation, scheduling with drying times, and SVG export in millimeters.

Choose Spanish, English, or the system language in Settings. Output connects to an EiBotBoard plotter over USB or through the Raspberry Pi bridge over Wi-Fi.

## Build and test

You need macOS 26 or later, Xcode 26 or later with the Metal Toolchain, XcodeGen, stable Rust, and Python 3.

```sh
cargo test --workspace --locked
python3 scripts/build-rust-ffi.py
xcodegen generate --spec macos/project.yml
xcodebuild -project macos/Vectorio.xcodeproj -scheme Vectorio test
```

If Rust was installed through Homebrew and `cargo` is missing from your terminal:

```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
```

## Install on macOS

### Download the installer

Download `Vectorio-<version>-arm64.dmg` from [Releases](https://github.com/gdx54/vectorio/releases), open it and drag **Vectorio** onto **Applications**. The distributed build requires a Mac with Apple silicon and macOS 26 or later.

If macOS asks you to review the downloaded ad hoc-signed app, use **System Settings → Privacy & Security → Open Anyway**.

### Build from source

```sh
python3 scripts/install-macos.py
```

This installs or updates `/Applications/Vectorio.app`. The installed app runs its binary directly: it does not need to read the source project or rebuild at startup. An open window keeps its current version until the next launch. If the build fails, the installer preserves the previously installed version.

The generated app uses a local ad hoc signature. An Apple-notarized installer is not available yet.

To build the `.dmg` yourself, run `python3 scripts/build-dmg.py`; it is written to `target/dist/`.

## Disk usage

`target/` contains generated files and is excluded from Git. The development profile disables debug symbols and incremental compilation to limit its size. Compiled dependencies still take up space and can be rebuilt when needed.

```sh
cargo clean
```

This also removes examples and screenshots generated inside `target/`. Save any output you want to keep before running it. It does not remove the installed app or projects saved outside `target/`.

## Documentation

The [documentation index](docs/README.md) groups it by area: Volume, Create, reference and history.

- [Features, installation, and keyboard shortcuts](LEEME.md).
- [Volume redesign plan](docs/volumen/plan-rediseno.md).
- [Volume architecture](docs/volumen/arquitectura.md), [test coverage](docs/volumen/pruebas.md), and [roadmap](docs/volumen/hoja-de-ruta.md).
- [Ink sets, optical mixing, and isolines](docs/volumen/ampliacion-g.md).
- [Output plan format](docs/referencia/formato-salida.md).
- [Reusable palettes and the unified scene catalog](docs/paletas-y-catalogo-escenas.md).
- [View-dependent contours and large-model performance](docs/volumen/contours-and-large-models.md).

The Rust core lives in `crates/vectorio-core`, session and worker logic in `crates/vectorio-engine`, and the UniFFI bridge in `crates/vectorio-ffi`. The app and its Spanish/English string catalog live in `macos/VectorioApp`. Existing `.vectorio` projects preserve objects, inks, and recipes. The previous egui source remains as historical reference outside the Cargo workspace.

## Contributing

Ideas, fixes, new generators, and effects are welcome. The Rust core is independent of the macOS interface. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Licenses and credits

Vectorio is distributed under the [MIT license](LICENSE). Third-party fonts retain the [SIL Open Font License 1.1](crates/vectorio-core/fonts/OFL.txt). The FastMarchingTopoPlot adaptation retains its [Unlicense](third_party/FastMarchingTopoPlot/UNLICENSE). Notices for meshopt-rs and meshoptimizer are included in [VOLUMETRIC_NOTICES.txt](packaging/macos/VOLUMETRIC_NOTICES.txt).
