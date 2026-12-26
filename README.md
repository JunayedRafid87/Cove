# Cove

A fast, light file manager for Windows 11 with a familiar layout, written in Rust.

- Tabs, two folders side by side, previews and quick search
- Opens ZIP, RAR, 7z and other archives like folders, and makes ZIP and 7z archives
- Tools beside the files: network monitor, launcher, desktop widgets, sharing with nearby devices and live wallpapers
- Takes its file, folder and drive icons from Windows itself

## Get it

Every build is on the [Actions page](https://github.com/JunayedRafid87/Cove/actions). Unzip it into a folder of its own and open `Cove.exe`; there is nothing to install.

## Build it

Rust on Windows with the MSVC tools: `cargo build --release --locked -p rf-app`. The whole recipe is in [.github/workflows/windows.yml](.github/workflows/windows.yml).

## Credits and license

Cove is a modified version of [Rusty Files](https://github.com/gelenmedya/rustyfiles), copyright (c) 2026 Özer Güzel (gelenmedya), and is not made or supported by that project. Both are under the [MIT license](LICENSE). Other parts are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

The tools are a separate program in [lighthouse/](lighthouse), started by Cove and under the [GPL-3.0](lighthouse/LICENSE); [its notice](lighthouse/NOTICE) says what they are made from.

Cove is not a Microsoft product. Windows and File Explorer are trademarks of Microsoft.
