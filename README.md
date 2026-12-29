# LoL Assist

Personal League of Legends post-game coaching desktop app for Kowaii. Feedback is shown after a game ends, not during play.

The window has three screens:

- **Latest game** — review of the match that just ended, including a Summoner's Rift map of your kills and deaths
- **Trends** — recent games, with Last 10 / Last 20
- **Versus Challenger** — your champion sample beside stored Challenger games

The window opens on the home page immediately. The League client identifies the signed-in summoner, profile, and region. That signed-in profile is saved on this PC. The last 20 finished games come from the Riot Games API, and matches already stored in MongoDB are reused. If the client is not running, the window says so and the sidebar shows the last saved profile. If no profile has been saved yet, the sidebar stays on Summoner#NA1. It does not present example games as your match history. `crates/lol-api` is the shared LCU and Riot Games API layer, including the local rank-data crawler.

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

## API layer

`crates/lol-api` is the reusable client for both local League Client (LCU) access and the official Riot Games League of Legends API. The desktop crate depends on it and re-exports it from `src-tauri/src/api.rs`. Screen code can call `lol_assist_lib::api::layer()` without talking to lockfiles or Riot hosts directly.

The earlier Challenger collector (`lol-coach` / `collect-challenger`) is not in this repository. Challenger match and timeline documents already stored in MongoDB database `lol_coaching` can still be read by the existing loader. New Challenger samples can be fetched through `LolApi::load_challenger_sample`.

### League Client (LCU)

The LCU client discovers a running League client from the `LeagueClientUx` process command line (`--app-port`, `--remoting-auth-token`, `--install-directory`) or from the install-directory `lockfile`. It authenticates to `https://127.0.0.1:{port}` with HTTP Basic user `riot`. The LCU password is kept in memory and is never logged.

If the client is not running, LCU calls return a clear unavailable state.

Used LCU endpoints:

- `GET /lol-summoner/v1/current-summoner`
- `GET /riotclient/region-locale`
- `GET /lol-match-history/v1/products/lol/current-summoner/matches`
- `GET /lol-match-history/v1/products/lol/{puuid}/matches`
- `GET /lol-match-history/v1/games/{gameId}`
- `GET /lol-match-history/v1/game-timelines/{gameId}`
- `GET /lol-gameflow/v1/gameflow-phase`
- `GET /lol-ranked/v1/current-ranked-stats`
- `GET /lol-game-data/assets/v1/champion-summary.json`

### Riot Games API

Other coding agents should call `lol_api::RiotApi` or the `riot-api` command instead of talking to Riot hosts directly. Full examples are in `crates/lol-api/README.md`.

Set `RIOT_API` in the same local `.env` file used for MongoDB, or in the process environment. `RIOT_API_KEY` is used only when `RIOT_API` is empty. The key is sent as `X-Riot-Token` and is never logged. The installed desktop app reads that `.env` from `LOL_ASSIST_ENV`, beside the executable, `%APPDATA%\lol-assist\.env`, or the working directory. The key is not shipped in the repository or the installer.

This key is limited to 20 requests per second and 100 requests per 2 minutes. The client enforces those windows and, on HTTP 429, waits for `Retry-After` before retrying.

```bash
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- lookup --riot-id "Kowaii#NA1"
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- player-matches --riot-id "Kowaii#NA1" --details --timelines --count 5
```

### Local rank data

`local-rank-data` identifies the signed-in player from the League client, determines that player's ranked solo queue rank, and crawls at least 50 matches from other players in the same rank through the Riot API wrapper. Stored matches are reused. If fewer than 50 can be collected, the script reports the shortfall. A watch loop reruns the crawl when a new account signs in. Results go to MongoDB database `lol_coaching` in `rank_matches`, `rank_timelines`, `rank_players`, `rank_runs`, and `rank_meta`. Each match stores its own `gameVersion` and `patch`, and `rank_meta` records the current patch.

Used Riot endpoints:

- `GET /riot/account/v1/accounts/by-riot-id/{gameName}/{tagLine}`
- `GET /riot/account/v1/accounts/by-puuid/{puuid}`
- `GET /lol/summoner/v4/summoners/by-puuid/{puuid}`
- `GET /lol/summoner/v4/summoners/{summonerId}`
- `GET /lol/league/v4/entries/by-puuid/{puuid}`
- `GET /lol/league/v4/entries/by-summoner/{summonerId}`
- `GET /lol/league/v4/entries/{queue}/{tier}/{division}`
- `GET /lol/league/v4/masterleagues/by-queue/{queue}`
- `GET /lol/league/v4/grandmasterleagues/by-queue/{queue}`
- `GET /lol/league/v4/challengerleagues/by-queue/{queue}`
- `GET /lol/match/v5/matches/by-puuid/{puuid}/ids`
- `GET /lol/match/v5/matches/{matchId}`
- `GET /lol/match/v5/matches/{matchId}/timeline`

Default routing is NA1 / Americas, matching `LOL_REGION=North America`.

### Shared interface

```rust
let api = lol_api::LolApi::from_env();
let status = api.status().await; // LCU and Riot availability
let local = api.load_local_player(Some("Kowaii#NA1"), 20, true).await;
let challenger = api.load_challenger_sample(&lol_api::ChallengerFetch::default()).await;
```

`load_local_player` prefers the signed-in LCU session. If the League client is not running and a Riot API key plus Riot ID are available, it falls back to Match-V5. Otherwise `source` is `unavailable`.

## How data is loaded

The home page opens immediately, with placeholders while match data is still loading. Those placeholders fill in as stored games and newly fetched games arrive.

1. **League client (LCU)** on this PC supplies the signed-in player: Riot ID, PUUID, region, gameflow phase, and client assets such as champion and item icons.
2. **MongoDB** database `lol_coaching` supplies previously stored match details and timelines for that player, plus Challenger comparison data. `local-rank-data` can also store same-rank matches in that database.
3. **Riot Games API** Match-V5 supplies the last 20 match ids and any match details or timelines that are not already in the database.
4. If the League client is not running, or you are not signed in, the screens say that plainly. They do not fall back to example games labeled as real.

Feedback is shown after a game ends. While a game is in progress, the Latest game screen stays on the previous finished match.

The local player is the account currently signed in to the League client. The app reads Riot ID (`gameName#tagLine`), region, profile icon, and the client PUUID from `/lol-summoner/v1/current-summoner`. After a successful read, that profile is saved to `%APPDATA%\lol-assist\last-profile.json` on Windows, or `~/.config/lol-assist/last-profile.json` on Linux and macOS. The file keeps the Riot ID, region, PUUID, and profile icon id. It does not store the LCU password, Riot API key, or MongoDB connection string. When the League client is detected, the app uses the current signed-in user and updates the saved profile. When the client is not detected, the sidebar loads that last saved profile. If no profile has ever been saved, the sidebar stays on Summoner#NA1. Match-V5 needs the encrypted Riot API PUUID, so the app looks that id up with Account-V1 `accounts/by-riot-id` and uses it for match history, stored-history lookup, and last-match metadata. It does not ask you to type a Riot ID for the main screens. LCU is not used to load match history.

Client credentials come from the League `lockfile`, or from the `LeagueClientUx` process command line (`--app-port` and `--remoting-auth-token`). The password stays in memory. It is not logged, displayed, or written to the repo.

LCU endpoints used:

- `GET /lol-summoner/v1/current-summoner`
- `GET /riotclient/region-locale`
- `GET /lol-gameflow/v1/gameflow-phase`
- champion, item, and splash assets from `/lol-game-data/assets/v1/`

Riot endpoints used for the local player's last 20 games:

- `GET /riot/account/v1/accounts/by-riot-id/{gameName}/{tagLine}`
- `GET /lol/match/v5/matches/by-puuid/{puuid}/ids`
- `GET /lol/match/v5/matches/{matchId}`
- `GET /lol/match/v5/matches/{matchId}/timeline`

Fetched matches are stored in `local_player_matches` and timelines in `player_timelines`. `player_matches` stays the Challenger collector's link collection and is not overwritten with full match documents. Each match and timeline is saved as soon as it is downloaded, and `player_history_meta` records progress after every stored game. If the app closes mid-fetch, the next launch reuses matches already in MongoDB and downloads only the missing ones. The newest stored match id is kept so later launches collect only newer match ids from Riot and combine those with the stored games to form the current set of 20. Older stored matches stay in MongoDB.

The client uses a local HTTPS port and a self-signed certificate. Requests go only to `127.0.0.1`.

### Configure MongoDB

Do not commit secrets. The MongoDB connection string is loaded from a local `.env` file, not from `config.toml` and not from the repository.

Copy the example and fill in the placeholders:

```bash
copy .env.example .env
```

`.env` is gitignored. `.env.example` contains empty `MONGODB_URI` and `MONGODB_DATABASE` placeholders only.

The desktop app, `organize-matches`, and `local-rank-data` read the same `.env` locations. The desktop app also reads `RIOT_API` from those files:

1. The file named by `LOL_ASSIST_ENV`, if that variable is set
2. `.env` beside the running executable, including the installed Windows app folder
3. The app config directory: `%APPDATA%\lol-assist\.env` on Windows, or `~/.config/lol-assist/.env` on Linux and macOS
4. `.env` in the current working directory
5. `.env` in the parent of the current working directory

A process environment variable `MONGODB_URI` or `MONGODB_DATABASE` overrides the file. `config.toml` can still set the database name and collection names. A `mongodb.uri` value in `config.toml` is ignored, so the connection string is not kept there.

`config.toml` remains available for non-secret settings. It is gitignored. You can also point `LOL_ASSIST_CONFIG` at a config file outside the repo.

```bash
copy config.example.toml config.toml
```

The Challenger loader looks for Riot Match-V5 shaped documents:

| Role | Default collection | Also tried |
| --- | --- | --- |
| Challenger match details | `matches` | `match_details`, `challenger_matches` |
| Challenger timelines | `timelines` | `match_timelines` |

`local_player_matches` stores the local player's Riot Match-V5 games after the first successful fetch. `player_matches` is left as Challenger link data. The three screens use the signed-in League client account for identity, then Riot match history for those games.

A document should look like a Riot match or timeline payload, with `metadata.matchId` and `info.participants` / `info.frames`. Collector documents that store the same payload under `match`, `timeline`, or `data` are also read, including when `info` is stored as a JSON string. Collection names can be changed in config.

Stored matches are organized for comparison in `docs/match-data.md`. Unique `matchId` values, patch (`15.24` from `gameVersion`), tracked player-match links, and the `match_participants` comparison rows are what Challenger and same-rank samples read. Run `organize-matches` against `lol_coaching` to deduplicate and build those rows. The Discord database is not part of this app. Your games still come from the signed-in League client.

If the URI is missing or the database cannot be read, your local games still load from the Riot Games API. Versus Challenger then says the Challenger data is unavailable. Without MongoDB, later launches cannot reuse stored matches and will call the Riot API again.

## Updates from GitHub Releases

The installed app uses the Tauri updater. It checks:

`https://github.com/CharmingDays/lol-assist/releases/latest/download/latest.json`

When a newer signed release is found, the window shows an update notice with the new version, **Install update**, and **Later**. Later hides the notice for now and leaves an update chip in the title bar. While an update runs, the window shows checking, download progress when GitHub reports a size, installing, ready to restart, up to date, or a failed check or install. Settings shows the same status.

The updater verifies every download against the public key in `src-tauri/tauri.conf.json`. Signature checks cannot be turned off.

### Public GitHub Releases

`CharmingDays/lol-assist` is a public repository. The installed app can download `latest.json` and the installer from GitHub Releases without credentials.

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
      "url": "https://github.com/CharmingDays/lol-assist/releases/download/v0.1.1/LoL-Assist_0.1.1_x64-setup.exe"
    }
  }
}
```

Upload the installer, the `.sig` file, and `latest.json` to the GitHub Release. The installed app reads `latest.json` from the latest release.

## Project layout

- `src/` — desktop UI
- `src-tauri/` — Rust / Tauri backend, League client loader, organized MongoDB comparisons, coaching summaries, updater
- `src-tauri/fixtures/lcu/` — recorded League client payloads used by tests
- `docs/match-data.md` — how stored matches are organized for patch-aware comparisons
- `crates/lol-api/` — shared LCU client, Riot Games API client, and local rank-data crawler
- `config.example.toml` — local config template
- `public/` — champion, item, splash, and Summoner's Rift minimap images used by the screens
