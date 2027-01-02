# CTRL+ALT+MONITOR

A lightweight Windows utility to save and restore display configurations.

CTRL+ALT+MONITOR captures the current Windows display topology and lets you restore saved profiles from the system tray.

## Project status

Early development. The initial milestone is a reliable Windows display capture/restore engine using the Windows CCD APIs.

## Build

Requirements:
- Rust stable
- Windows 10/11
- Visual Studio Build Tools with the MSVC C++ build tools

```powershell
cargo build --release
```

The executable is generated at `target/release/ctrl-alt-monitor.exe`.

## Continuous integration

GitHub Actions builds and tests the project on Windows for pushes and pull requests to `main`. The compiled executable is uploaded as a workflow artifact. Pushing a version tag such as `v0.1.0` also creates a GitHub Release containing the executable.

## License

MIT
