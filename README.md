<p align="center">
  <strong>English</strong> · <a href="README.ru.md">Русский</a>
</p>

# champy_pc

Native Windows VPN client written in pure **Rust** (`eframe 0.38` / `egui 0.38` / `glow` — no WebView2, no Electron), powered by **XTLS/Xray-core** (`v26.12.22`) and **Wintun** (`0.14.1`), inspired by Material 3 Expressive and [`champy`](https://github.com/dizofdx/champy).

[![CI](https://img.shields.io/github/actions/workflow/status/dizofdx/champy_pc/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/dizofdx/champy_pc/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/dizofdx/champy_pc?style=flat-square&label=Release)](https://github.com/dizofdx/champy_pc/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square)](https://github.com/dizofdx/champy_pc/releases/latest)
[![License](https://img.shields.io/github/license/dizofdx/champy_pc?style=flat-square)](LICENSE)

<p align="center">
  <img src="docs/screenshots/desktop-sidebar.png" alt="champy_pc desktop sidebar view (Liquid Glass)" height="360">
  &nbsp;
  <img src="docs/screenshots/compact-pill.png" alt="champy_pc compact floating pill view" height="360">
</p>
<p align="center">
  <sub>Desktop Sidebar &amp; Compact Floating Pill layouts (Liquid Glass theme, demo subscription data)</sub>
</p>

## Key Features

- **Tunnel Modes**
  - **System Proxy** (`http` + `socks`) with automatic WinINet snapshot and rollback on exit.
  - **Native TUN** (`wintun.dll 0.14.1`) with WFP DNS leak protection, IPv6 routing (with Windows registry check), per-process Windows split tunneling, graceful `CTRL_BREAK_EVENT`, and `WeakHostSend` rollback.
- **Materials & Customization**
  - Frameless titlebar with native **Windows 11 Snap Layouts** (`SetWindowSubclass`).
  - **Liquid Glass** (2-pass GPU Kawase blur + subtle top highlight), experimental **Windows 11 Mica / Acrylic**, **Solid M3**, and **AMOLED**.
  - Switchable navigation layouts: **Sidebar** / **Compact Rail** / **Floating bottom pill bar**.
  - Auto-generated palette from 4 dominant wallpaper colors (OKLab k-means), Windows accent color, custom HEX, and saturation slider.
  - Live wallpapers (`PNG/JPG/JPEG/WebP`, animated `GIF/WebP`, and `MP4` loop via Windows Media Foundation) with auto-pause when minimized or in the tray.
  - Theme presets (*Chumpy Olive*, *Cyber Glass*, *Mica Clean*, *AMOLED Mono*) and whitelist-only export/import (`champy-theme:v1:...` / `.json` — no local paths or subscriptions).
- **Protocols & Daily Usability**
  - `VLESS/Reality`, `VMess`, `Trojan`, `Shadowsocks`, `Hysteria2`, `WireGuard`, `SOCKS/HTTP`, raw Xray JSON, and Clash YAML.
  - Bento Home dashboard: subscription card (`subscription-userinfo`), 60-second speed sparkline, quick toggles (regional bypass / LAN / spoofer), and optional exit-IP card (strictly through active SOCKS5h).
  - **Happ / INCY / Off** spoofer, **`#DIR`** flat view across all subscriptions, **`#expiemember`** auto-switching (Wi-Fi ↔ Ethernet / SSID), **Single Instance**, live charts, and core logs.

## Installation: Setup `.exe` vs Portable `.zip`

Download either package for Windows 10/11 (x64) from [Releases](https://github.com/dizofdx/champy_pc/releases/latest):

| Variant | Data Location | `ChampyVpnService` | Best For |
| :--- | :--- | :--- | :--- |
| **`champy_pc-<ver>-windows-x64-setup.exe`** | `%LOCALAPPDATA%\dizofdx\champy_pc\data` | Optional checkbox install (Native TUN without repeated UAC prompts) | Primary PC, standard install in `Program Files\champy_pc` |
| **`champy_pc-<ver>-windows-x64-portable.zip`** | `data\` subfolder next to `champy.exe` (`portable` marker enabled) | Not installed (uses portable UAC helper `champy-service.exe --helper`) | USB drives, portable folders, no-install usage |

> **Windows SmartScreen:** Release binaries are open-source and not signed with a paid EV certificate, so Windows SmartScreen may show *Unknown publisher*. Verify the download against `SHA256SUMS.txt` from the same release before running:
> ```powershell
> Get-FileHash .\champy_pc-0.2.0-windows-x64-setup.exe -Algorithm SHA256
> ```
> If the checksum matches, choose *More info → Run anyway*.

<details>
<summary><b>Workspace Architecture</b></summary>

- `crates/champy-core` — protocol parsers, `XrayConfigBuilder`, `#DIR`, `#expiemember`, `ThemePresetV1`, SQLite (WAL), gRPC `StatsService`.
- `crates/champy-win` — WinINet, Job Object + `CTRL_BREAK_EVENT`, `WeakHostSend`, WLAN/IP Helper, SDDL Named Pipe, DWM Mica/Acrylic + Snap Layouts, Media Foundation MP4 decoder, SHA-256 asset verification.
- `crates/champy-service` — privileged `champy-service.exe` (`--service` / `--install` / `--uninstall` / `--helper`).
- `crates/champy-app` — native GUI (`champy.exe`), system tray, live wallpapers, GPU Kawase Blur, core controller.

</details>

<details>
<summary><b>Build from Source</b></summary>

Requires Windows x64, Rust (`stable`, MSVC), and optionally [Inno Setup 6](https://jrsoftware.org/isinfo.php) for the `.exe` installer.

```powershell
# 1. Fetch official Xray-core v26.12.22 and Wintun 0.14.1 with SHA-256 verification
./scripts/fetch-assets.ps1 -OutDir runtime

# 2. Run tests and build release binaries
cargo test --workspace
cargo build --release --workspace

# 3. Package portable.zip, setup.exe (if ISCC is installed), and SHA256SUMS.txt
./scripts/package-release.ps1 -Version 0.2.0
```

</details>

## Security

This repository contains no real subscription URLs, tokens, HWIDs, local SQLite databases, `settings.json`, `xray.exe`, or `wintun.dll`. External core binaries are always downloaded from official upstream releases and checked against pinned SHA-256 hashes.

## License

- `champy_pc` source code: **MIT** ([LICENSE](LICENSE)).
- Third-party components and fonts: [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
