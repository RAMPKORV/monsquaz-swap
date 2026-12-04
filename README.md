# Monsquaz Swap

A cross-platform desktop host for **anonymous, Discord-native music-swap
events**. Participants seed a track (usually a tracker module), receive tracks
they have never worked on, edit them, and pass them on. Nobody learns who
worked on what until the reveal. The result is a collaborative album made by
surprise.

> Status: **beta, v0.3.1.** Classic rounds and queue events run end to end:
> joining, the roster lock, offers and claims, deadlines, fill-ins, the reveal,
> exports, and roster controls. The Windows installer is unsigned; macOS waits
> for signing. The host UI and the Discord bot ship in one desktop app.

## Why

The original Monsquaz Swap ran on a website. Hosting, accounts, uploads, and
notifications were the pain. Discord already has the people, roles, DMs, and
file transport; the host only needs a small local app that runs the bot and
keeps the schedule, files, and credits.

## Stack

- **Tauri 2.12** desktop shell (Windows + Linux; macOS deferred until signing)
- **Rust** for the domain, scheduler, SQLite, file pipeline, and Discord bot
- **Twilight 0.18** for Discord (no privileged intents; DM-first)
- **rusqlite** (bundled SQLite) with a simple migration ladder
- **React 19 + TypeScript + Vite** for the host UI
- **openmpt123** sidecar for module preview (and future rendering)
- **SQLite issue tracker + append-only ledger** in `tools/project/`

## Quick start

Prerequisites: Rust 1.90+, Node 24+, pnpm 12, and the Tauri system
dependencies for your OS (WebKitGTK 4.1 on Linux).

```bash
pnpm install
scripts/openmpt-sidecar.sh   # the bundled audio tool; run before a build
pnpm tauri dev               # development app
pnpm tauri build             # platform installers
cargo test --workspace
scripts/check.sh             # tracker + spec + UI + Rust checks
```

`scripts/openmpt-sidecar.sh` builds the static openmpt123 binary for the host
target. Run it once before `pnpm tauri build`, or the installer has no audio
preview tool. The release workflow runs it for each platform.

On the first start, open Settings and add the bot token, then map the
announcement and reveal channels. `docs/SETUP.md` has the Discord steps. A
host without a bot token can still create an event and inspect the host
screens; the development build also has a local demo (`?demo=1`).

## Repository map

```
crates/swap-core/     pure domain, invariants, scheduler (no I/O)
src-tauri/            Tauri shell, commands, services, bot supervisor
ui/                   React/TypeScript host UI
specs/features/       hand-written Gherkin acceptance specs
docs/                 PRD, event settings, architecture, research, roadmap
ai-rules/             agent and contributor rules
tools/project/        SQLite tracker CLI + schema
project/ledger/       committed append-only ledger dump
```

## Releases

GitHub Releases, built by GitHub Actions from a signed tag on `main`:

- Windows: NSIS installer (unsigned; SmartScreen will warn)
- Linux: `.deb` and AppImage
- macOS: deferred until Apple Developer signing/notarization is funded
- Auto-update: off in v1; installers are published per tag

### Install from a release

1. Open the latest release on GitHub and download the asset for your system:
   `monsquaz-swap_<version>_x64-setup.exe` on Windows, or the `.deb` or
   `.AppImage` on Linux.
2. Run `sha256sum -c SHA256SUMS` (or `gh attestation verify <asset> --repo
   RAMPKORV/monsquaz-swap`) before you install.
3. Windows: run the NSIS installer. SmartScreen shows "Unknown publisher"
   because v1 is unsigned. Linux: `sudo apt install ./<name>.deb`, or mark the
   AppImage executable and run it.
4. Start the app, add the bot token in Settings, and follow `docs/SETUP.md`.

The bundled openmpt123 sidecar is inside the installer. No extra audio tool is
needed. macOS is not shipped in v1.

## License

Code: MIT. Event albums: CC BY-NC-SA 4.0 by default (participants retain
authorship). See `LICENSE` and `docs/PRIVACY.md`.
