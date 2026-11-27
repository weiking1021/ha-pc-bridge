# ha-pc-bridge

**English** | [繁體中文](README.zh-TW.md)

A cross-platform desktop client and [Home Assistant](https://www.home-assistant.io/) custom integration that bridges your PC and Home Assistant over a local WebSocket connection—with zero hardcoded URLs, automatic mDNS discovery, and encrypted 4-digit PIN pairing.

## Features

- **Zero-config LAN Discovery & Encrypted Pairing**
  - Uses mDNS (`_pc-bridge._tcp.local.` and `_home-assistant._tcp.local.`) so Home Assistant discovers your PC automatically and the PC always resolves your Home Assistant instance's latest LAN address.
  - Pairs via a temporary 4-digit PIN using ephemeral **X25519** key exchange, **HKDF-SHA256** key derivation, **HMAC-SHA256** verification, and **AES-256-GCM** encrypted credential delivery.
- **Modular Capabilities** (each module can be toggled and configured independently in the desktop app):
  - **Desktop Notifications (`notify`)**: Displays Home Assistant notifications as native desktop toasts (supports `notify.send_message` text and `notify.<device>` with `data.image`).
  - **Media Player (`media_player`)**: Exposes system media playback controls, track metadata, and master volume to Home Assistant.
  - **Activity & Idle (`idle`)**: Reports whether the PC is actively in use or idle, with configurable idle threshold and reporting interval.
  - **Screen Lock (`screen_lock`)**: Reports current screen lock state and exposes a Lock Screen button.
  - **Battery (`battery`)**: Reports laptop battery percentage and charging status.
  - **Power Controls (`power`)**: Exposes Sleep, Reboot, and Shutdown buttons (disabled by default to prevent accidental triggers).
- **System Tray & Localization**
  - Runs quietly in the system tray, supports launch at login, and automatically follows your system locale (English and Traditional Chinese built in).

## Installation

### 1. Home Assistant Integration

**Option A: HACS (Recommended)**

1. Open **HACS** in Home Assistant → **⋮** (top-right menu) → **Custom repositories**.
2. Add `https://github.com/weiking1021/ha-pc-bridge` with category **Integration**.
3. Search for **PC Bridge**, install it, and restart Home Assistant.

**Option B: Manual**

1. Download `pc_bridge_ha_component.zip` from [Releases](https://github.com/weiking1021/ha-pc-bridge/releases) and extract its contents into `config/custom_components/pc_bridge/` (or copy `custom_components/pc_bridge` directly from this repository).
2. Restart Home Assistant.

### 2. PC Client

Download the package for your platform from [Releases](https://github.com/weiking1021/ha-pc-bridge/releases):

| Platform | Package |
|---|---|
| Windows (x86_64) | NSIS installer (`*-setup.exe`) or portable zip (`ha-pc-bridge_*_x64_portable.zip`) |
| Linux (x86_64) | `.deb` package (`ha-pc-bridge_*_amd64.deb`, install via `sudo apt install ./ha-pc-bridge_*.deb`) or standalone `ha-pc-bridge` binary |

## Pairing

1. Open **HA PC Bridge** on your PC and go to the **Pairing** view to display a temporary 4-digit PIN.
2. In Home Assistant, open **Settings → Devices & services**. If your PC was discovered via mDNS, click **Configure** on the discovered **PC Bridge** entry; otherwise click **Add Integration** and search for **PC Bridge**.
3. Enter the 4-digit PIN shown on your PC. Once verified, the PC connects immediately over WebSocket and registers its enabled entities.

## Build & Package from Source

### Using Docker BuildKit (Recommended)

The included [Dockerfile](Dockerfile) builds all targets reproducibly:

```bash
# Linux
./package.sh all        # Build Linux, Windows, and HA component zip into out/
./package.sh linux      # Build Linux binary + .deb
./package.sh windows    # Cross-compile Windows NSIS installer + portable zip (cargo-xwin)
./package.sh ha         # Package Home Assistant custom_component zip
./package.sh check      # Run cargo clippy + cargo test in container
```

On Windows PowerShell:

```powershell
.\package.ps1 -Target all
```

### Local Development (`client/`)

Requirements: [Rust](https://rustup.rs/) (stable), Node.js 22+, and [Tauri 2 prerequisites](https://tauri.app/start/prerequisites/) (WebView2 + MSVC build tools on Windows; `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `libasound2-dev`, `libdbus-1-dev`, etc. on Debian/Ubuntu).

```bash
cd client
npm ci
npm run tauri dev
```

## Protocol

See [PROTOCOL.md](PROTOCOL.md) for the mDNS records, X25519/AES-256-GCM pairing handshake, and WebSocket message schema.

## License

[MIT](client/package.json)
