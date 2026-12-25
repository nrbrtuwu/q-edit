# Building q-edit

## You need

- Windows 10 or 11, 64 bit
- [Rust](https://rustup.rs) (stable, MSVC) and the Visual Studio C++ build tools with a Windows SDK
- FFmpeg 8.1 (`ffmpeg` and `ffprobe`) on `PATH`, or its folder in `QEDIT_FFMPEG`
- For captions while developing: `whisper-cli.exe` on `PATH` or its folder in `QEDIT_WHISPER`
- For installers: [Inno Setup 6](https://jrsoftware.org/isinfo.php)
- For ARM64: the "MSVC ARM64 build tools" of Visual Studio and `rustup target add aarch64-pc-windows-msvc`

## Build and test

```powershell
cargo run -p q-edit                # development build
cargo build --release -p q-edit    # target\release\q-edit.exe
cargo test --workspace             # makes its own test media with FFmpeg
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Set `QEDIT_HOME` to a folder of your own to keep a development build away from the settings in
`%APPDATA%\q-edit`. The C runtime is linked into the program (`.cargo/config.toml`), so q-edit.exe needs no
Visual C++ package. Its icons, version and manifest are written by `crates/app/build.rs`.

The release profile uses thin LTO with 4 code units: full LTO with one unit made q-edit.exe only 5 % smaller
(23.8 instead of 25.2 million bytes) and took twice as long to build.

## Installers

```powershell
powershell -ExecutionPolicy Bypass -File packaging\fetch-parts.ps1              # once: FFmpeg, whisper.cpp
powershell -ExecutionPolicy Bypass -File packaging\build.ps1                    # x64
powershell -ExecutionPolicy Bypass -File packaging\fetch-parts.ps1 -Arch arm64
powershell -ExecutionPolicy Bypass -File packaging\build.ps1 -Arch arm64        # Windows on ARM
```

The result is `packaging\Output\q-edit-Setup-<version>[-arm64].exe`; the version is the one in the root
`Cargo.toml`. `-Parts <folder>` takes the downloaded programs from another checkout's `packaging` folder.

The installer is per user (the wizard can install for everyone), puts q-edit in the Start menu and
optionally on the desktop, and opens `.qedit` files with it. It has the same AppId as every version since
1.0, so it upgrades an installed 1.x or 2.x and removes the Python program's files. Settings, templates and
speech models in `%APPDATA%\q-edit` are never touched.

### Trying an installer

`build.ps1 -Test` makes an installer with another AppId, without shortcuts, file type, uninstall entry or
anything it starts, so it can't disturb an installed q-edit:

```powershell
packaging\Output\q-edit-Setup-<version>-test.exe /VERYSILENT /CURRENTUSER /DIR=C:\Temp\q-edit-test
```

Delete the folder afterwards.

## Continuous integration

`.github/workflows/build.yml` checks format, clippy, the tests and `THIRD-PARTY.md` on pushes and pull
requests to `main` and `rust`. For version tags (`v*`) and when started by hand it also builds both
installers and keeps them as artifacts. It publishes nothing.

## A release

1. Set `version` under `[workspace.package]` in `Cargo.toml`, run `cargo check` so `Cargo.lock` follows, and
   update `CHANGELOG.md`.
2. After changing dependencies: `tools\third_party.ps1`.
3. Test, build both installers, try the x64 one (on a spare PC or account for the real upgrade).
4. Commit, tag `vX.Y.Z`, push, and publish a GitHub release by hand with both installers. The notes should
   say what changed, mention the SmartScreen warning (the installers are not signed) and name the FFmpeg
   source (GPL), see `THIRD-PARTY.md`.
