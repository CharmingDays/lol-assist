# lol-api

Shared League of Legends API layer for lol-assist. Other coding agents should use this crate, or the `riot-api` command, instead of calling the Riot Games League of Legends API or the local LCU API directly.

The LCU client still discovers the running League client and reads the signed-in player's identity. The desktop app loads that player's match history from the Riot Games API.

## Riot Games API wrapper

Use `lol_api::RiotApi` from Rust, or `riot-api` from a shell.

### Environment

| Variable | Purpose |
| --- | --- |
| `RIOT_API` | Riot Games API key. Preferred. Read from the process environment or the same local `.env` files as `MONGODB_URI`. |
| `RIOT_API_KEY` | Fallback when `RIOT_API` is empty. |
| `LOL_REGION` | Platform routing label, default `North America` (`na1` / `americas`). |

Do not put the key in source, docs, command-line arguments, or logs. The wrapper sends it as `X-Riot-Token` and never prints it.

The key is limited to 20 requests per second and 100 requests per 2 minutes. The wrapper enforces those windows. On HTTP 429 it waits for `Retry-After` and retries.

### Library

```rust
use lol_api::riot::{MatchQuery, RiotApi};

let api = RiotApi::from_env()?;
let lookup = api.lookup_riot_id("Kowaii#NA1").await?;
let ids = api.match_ids(&lookup.account.puuid, &MatchQuery::default()).await?;
let game = api.match_by_id(&ids[0]).await?;
let timeline = api.timeline_by_id(&ids[0]).await?;
let challenger = api.challenger_league("RANKED_SOLO_5x5").await?;
```

Useful methods:

- `RiotApi::from_env()` / `from_env_for_region("NA1")`
- `lookup_riot_id` — account, summoner, and league entries
- `account_by_riot_id`, `account_by_puuid`
- `summoner_by_puuid`, `summoner_by_id`
- `league_by_puuid`, `league_by_summoner`
- `challenger_league`
- `match_ids`, `match_by_id`, `timeline_by_id`
- `player_matches` / `player_matches_by_riot_id`
- `challenger_sample`

`RiotClient` remains available for lower-level calls. `LolApi` still combines LCU and Riot for the desktop app.

## Local rank data

`local-rank-data` crawls comparison matches for players in the signed-in player's ranked solo queue rank. It collects at least 50 unique matches. Matches already stored in MongoDB are reused. If fewer than 50 can be collected, the report includes the shortfall and does not treat the smaller set as enough.

```bash
cargo run --manifest-path crates/lol-api/Cargo.toml --bin local-rank-data -- watch
cargo run --manifest-path crates/lol-api/Cargo.toml --bin local-rank-data -- run --min-matches 50
```

The watch loop polls the League client. When a new account signs in, the PUUID changes and the crawl runs. Rank comes from Riot league entries for that PUUID, with LCU ranked stats as a fallback. Same-rank players are loaded through `RiotApi`.

Stored in database `lol_coaching` only:

- `rank_players`
- `rank_matches` — Match-V5 plus `gameVersion`, `patch`, and `currentPatch`
- `rank_timelines`
- `rank_runs`
- `rank_meta` — current patch

Needs `RIOT_API` or `RIOT_API_KEY`, `MONGODB_URI`, and the League client signed in. `MONGODB_URI` and `MONGODB_DATABASE` are read from the same `.env` file as the desktop app, beside the executable or in the app config directory. A process environment variable overrides the file. The Discord database is never used.

### Command line

From the repo root:

```bash
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- status
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- lookup --riot-id "Kowaii#NA1"
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- match-ids --riot-id "Kowaii#NA1" --count 5 --queue 420
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- player-matches --riot-id "Kowaii#NA1" --details --timelines --count 5
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- match --id NA1_123
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- timeline --id NA1_123
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- challenger --queue RANKED_SOLO_5x5
cargo run --manifest-path crates/lol-api/Cargo.toml --bin riot-api -- challenger-sample --players 5 --matches 3
```

Successful commands print:

```json
{ "ok": true, "data": { } }
```

Failures print `{ "ok": false, "error": "..." }` to stderr and exit non-zero. `status` reports whether a key is configured. It does not print the key.

### Endpoints

- `GET /riot/account/v1/accounts/by-riot-id/{gameName}/{tagLine}`
- `GET /riot/account/v1/accounts/by-puuid/{puuid}`
- `GET /lol/summoner/v4/summoners/by-puuid/{puuid}`
- `GET /lol/summoner/v4/summoners/{summonerId}`
- `GET /lol/league/v4/entries/by-puuid/{puuid}`
- `GET /lol/league/v4/entries/by-summoner/{summonerId}`
- `GET /lol/league/v4/challengerleagues/by-queue/{queue}`
- `GET /lol/match/v5/matches/by-puuid/{puuid}/ids`
- `GET /lol/match/v5/matches/{matchId}`
- `GET /lol/match/v5/matches/{matchId}/timeline`
