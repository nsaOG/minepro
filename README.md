# MinePro (Rust Edition)

A lightweight, fast Minecraft launcher built in pure Rust (`eframe` / `egui`) with a Modrinth-inspired dark UI.

## Features
- **Modrinth-style Dark UI** with emerald green accents, sidebar navigation, and instance cards
- **Multiple Instances** — Create, copy, edit, and delete isolated `.minecraft` instances
- **Any Minecraft Version** — Fetches Mojang's official `version_manifest_v2.json` (releases & snapshots)
- **Mod Loaders & OptiFine** — Vanilla, Fabric, Quilt, Forge, and OptiFine support
- **Built-in Modrinth Browser** — Search and one-click install **Mods**, **Modpacks** (`.mrpack`), **Resource Packs / Texture Packs**, and **Shaders**, plus local `.mrpack` import
- **Offline + Online Microsoft Accounts** — Create offline profiles (with standard Minecraft offline UUIDs) or sign in via Microsoft OAuth Device Code + Xbox Live + Minecraft Services (configure your own Azure Client ID)
- **Automatic Java Downloader** — Automatically detects installed Java or downloads Adoptium Temurin JRE 8 / 17 / 21 per Minecraft version
- **Live In-Game Logs** — Color-coded live console viewer with filter, copy, and log saving

## How to Build & Run (like `npm run dev`)
1. Install **Rust** (`winget install Rustlang.Rustup`) and **Visual Studio C++ Build Tools** ("Desktop development with C++").
2. Open a terminal in `C:\Users\nsaOG_\Desktop\minepro` and run:

```powershell
# Run in dev mode with live terminal output:
cargo run

# Or build a tiny standalone release executable (target\release\minepro.exe):
cargo build --release
```
