# Bento Drop

Tray utility for Windows 10/11 that transfers files and clipboard text between a PC and a phone over local Wi-Fi. Built with Rust, Tauri v2, and Vanilla TypeScript.

![Bento Drop Preview](docs/preview.png)

## Footprint & Specs

- **Binary size:** 10,2 MB (ento-drop.exe), NSIS installer: 2,3 MB
- **Stack:** Rust (	iny_http, qrcode, local-ip-address, zip), Tauri v2, Vanilla TS/CSS
- **Install path:** %LOCALAPPDATA%\Bento\bento-drop\ (shared localization with Bento Suite via %LOCALAPPDATA%\Bento\_shared\settings.json)

## How it works

1. Launches in the system tray (skipTaskbar: true) and starts a local HTTP server on port 58420 (falls back to an ephemeral port if occupied).
2. Filters out virtual network adapters (WSL, Hyper-V, VirtualBox, Radmin, WireGuard, Tailscale) to pick the active LAN IPv4 address and renders an inline SVG QR code with a 4-digit session token (?t=XXXX).
3. Scanning the QR code opens a mobile web page on the phone:
   - **Phone → PC:** Streams uploads directly to Downloads in 64 KB chunks via .bentopart temporary files, renaming atomically only after EOF.
   - **PC → Phone:** Serves shared files with HTTP 206 byte-range support (for iOS/Android video downloads) or packs multiple files into an uncompressed STORE ZIP on the fly (/download-all).
   - **Text / Links:** Sends plain text from the phone directly into the Windows clipboard.
4. Enforces single-instance locking and blocks client IPs for 60 seconds after 5 failed PIN attempts (HTTP 429).

## Installation

Download Bento Drop_0.1.2_x64-setup.exe or the standalone ento-drop.exe from [Releases](https://github.com).

## Build from source

```powershell
npm install
npm run tauri build
```