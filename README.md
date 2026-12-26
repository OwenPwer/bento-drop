# Bento Drop

**Instant local Wi-Fi file transfer between PC and smartphone via QR code — no cables, no cloud, no compression.**  
Part of the **Bento Suite** ecosystem by **OwenPers** (`Soft Bento` UI, `EN / RU`).

---

## Features
- **Zero-config QR pairing:** Scan with any phone camera to open the local transfer page immediately.
- **Bidirectional transfer:** Send photos/files from phone to PC (`Downloads`) with live progress bar, or drop files onto the PC shelf to download on your phone.
- **Privacy & Security:** Traffic stays strictly inside your local Wi-Fi network, protected by a 4-digit session PIN token and blurred IP badge.
- **Smart Network Detection:** Automatically filters out virtual adapters (Radmin, VirtualBox, WSL, VPNs) with manual IP switching.
- **Tray-first Soft Bento UI:** Borderless dark interface (`#16181E`), seamless `EN | RU` switch, custom tray menu, and `--hub-mode` support.

## Installation
Download the latest bilingual installer (`Bento Drop_0.1.0_x64-setup.exe`) from [Releases](https://github.com).

## Tech Stack
- **Backend:** Rust + Tauri v2 + `tiny_http` + `qrcode`
- **Frontend:** Vanilla TypeScript / HTML / CSS (zero heavy frameworks)

## License
[MIT](LICENSE) © OwenPers