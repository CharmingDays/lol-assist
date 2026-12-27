# LoL Coaching

Personal League of Legends post-game coaching desktop app for Kowaii. Feedback is shown after a game ends, not during play.

The window has three screens:

- **Last game** — review of the match that just ended
- **Trends** — recent games, with Last 10 / Last 20 / Last 50
- **Versus Challenger** — your champion sample beside stored Challenger games

When no data source is configured, every screen uses clearly labeled **Example data** so the layout can be opened and reviewed. The app does not call the Riot API.

## Requirements

- Windows 10 or 11 for the intended desktop window
- [Rust](https://rustup.rs/) 1.94 or newer
- Node.js 20+
- Windows: Microsoft Edge WebView2 (already present on current Windows)
- Linux build machine: Tauri 2 packages, including `libwebkit2gtk-4.1-dev`

## Run it

```bash
npm install
npm run tauri dev
```

That opens the desktop window. Use the left sidebar to switch screens.

To produce a release build on the current machine:

```bash
npm run tauri build
```

On Windows this creates an installer under `src-tauri/target/release/bundle/`. Signed updater artifacts also need the private signing key described below.

## How data is loaded

The UI always opens. Data comes from the first source that works:

1. **MongoDB**, if a URI is configured
2. **Example data**, if MongoDB is missing, unreachable, or has no usable player games

Challenger match details and timelines live in MongoDB database `lol_coaching`. That collector copy is not stored in this repo. Your own match history is not collected yet. Until player matches exist, the app keeps showing labeled example player games even if Challenger documents can be read.

### Configure MongoDB

Do not commit secrets. Use environment variables or a local config file.

Environment variables:

```bash
MONGODB_URI=mongodb://localhost:27017
MONGODB_DATABASE=lol_coaching
LOL_RIOT_ID=Kowaii#NA1
LOL_REGION=North America
```

Or copy the example config and edit it:

```bash
copy config.example.toml config.toml
```

`config.toml` is gitignored. You can also point `LOL_ASSIST_CONFIG` at a config file outside the repo.

The app looks for Riot Match-V5 shaped documents:

| Role | Default collection | Also tried |
| --- | --- | --- |
| Challenger match details | `matches` | `match_details`, `challenger_matches` |
| Challenger timelines | `timelines` | `match_timelines` |
| Your match details | `player_matches` | `user_matches`, `my_matches` |
| Your timelines | `player_timelines` | `user_timelines` |

If your games are not in a player collection, the loader also searches the Challenger match collection for your Riot ID or PUUID.

A document should look like a Riot match or timeline payload, with `metadata.matchId` and `info.participants` / `info.frames`. Collection names can be changed in config.

If the URI is set but the database cannot be read, the window still opens on labeled example data and Settings explains the failure.

## Updates from GitHub Releases

The installed app uses the Tauri updater. It checks:

`https://github.com/CharmingDays/lol-assist/releases/latest/download/latest.json`

Settings has **Check for updates**. If a newer signed release is found, the app can download and install it.

The updater verifies every download against the public key in `src-tauri/tauri.conf.json`. Signature checks cannot be turned off.

### Private repository limitation

`CharmingDays/lol-assist` is intended to be a private GitHub repository. A private repository **does** stop the installed app from downloading `latest.json` and the installer assets unless the request is authenticated.

Unauthenticated requests to a private repo return 404. The app does not ship a GitHub token. If the repo stays private, either:

- keep a separate **public** releases repository and point the updater there, or
- set a read-only token on the machine that runs the app, using `LOL_ASSIST_UPDATE_TOKEN` or `updates.github_token` in local `config.toml`

Even with a token, GitHub's `releases/latest/download/...` URLs often ignore `Authorization` on private repositories. A private release feed is therefore unreliable for an installed desktop app. A public release asset URL is the setup the updater expects.

Do not commit tokens or the signing private key.

### Signing keys

Generate a keypair once and keep the private key off Git:

```bash
npm run tauri signer generate -- -w ~/.tauri/lol-assist.key
```

- The **public** key belongs in `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`. This repo already contains the public key for the current updater identity.
- The **private** key signs release artifacts. Store it in a password manager or CI secret. If it is lost, already-installed copies cannot accept new updates.

This repository does not contain the private key.

### Publishing a release

Do this on a machine that has the private key. Do not commit the key.

```bash
# Linux / macOS
export TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/lol-assist.key)"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""   # only if the key has a password

# Windows PowerShell
# $env:TAURI_SIGNING_PRIVATE_KEY = Get-Content $HOME\.tauri\lol-assist.key -Raw
```

Then bump the version in `package.json`, `src-tauri/tauri.conf.json`, and `src-tauri/Cargo.toml`, and build:

```bash
npm run tauri build
```

On Windows the updater artifacts are the NSIS installer or MSI plus matching `.sig` files. Create `latest.json` with the new version, the download URL of the installer, and the **contents** of the `.sig` file:

```json
{
  "version": "0.1.1",
  "notes": "Post-game coaching update",
  "pub_date": "2026-12-27T00:00:00Z",
  "platforms": {
    "windows-x86_64": {
      "signature": "CONTENTS OF THE .sig FILE",
      "url": "https://github.com/CharmingDays/lol-assist/releases/download/v0.1.1/LoL.Coaching_0.1.1_x64-setup.exe"
    }
  }
}
```

Upload the installer, the `.sig` file, and `latest.json` to the GitHub Release. The installed app reads `latest.json` from the latest release.

## Project layout

- `src/` — desktop UI
- `src-tauri/` — Rust / Tauri backend, MongoDB loader, coaching summaries, updater
- `config.example.toml` — local config template
- `public/` — champion, item, and splash images used by the example screens
