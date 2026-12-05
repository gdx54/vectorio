# Contributing to Vectorio

Vectorio started as a tool for my own plotter drawings. I'd be happy to have other people help shape it: fixes, new generators or drawing effects, usability improvements, documentation, and examples are all welcome.

## Getting started

Use stable Rust, Python 3, Xcode 26+ with the Metal Toolchain, and XcodeGen:

```sh
cargo test --workspace --locked
python3 scripts/build-rust-ffi.py
xcodegen generate --spec macos/project.yml
xcodebuild -project macos/Vectorio.xcodeproj -scheme Vectorio test
```

On macOS, install or update the app with:

```sh
python3 scripts/install-macos.py
```

The installer targets `/Applications/Vectorio.app`. It preserves the previous version if compilation fails. Keep any windows containing work open; they continue running their existing version until the next launch.

## Windows and Linux

The Rust core can be used independently of the macOS app. The current desktop interface uses SwiftUI, AppKit, and Metal.

## Working on a change

- Keep objects/layers independent from inks.
- Preserve the Spanish interface and add matching English translations in `macos/VectorioApp/Resources/Localizable.xcstrings`.
- Keep SVG output vector-based and measured in millimeters; respect pen widths and paper clipping.
- Keep expensive calculations off the interface thread and preserve cancellation behavior.
- Explain the problem, resulting behavior, and relevant validation in your pull request. Run checks appropriate to the change.
- Preserve historical SVG equivalence where a change is intended to leave existing algorithms unchanged.

For the project layout and current limitations, see [README.md](README.md) and the [feature guide](LEEME.md).
