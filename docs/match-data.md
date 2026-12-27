# Stored match data

This note describes how `lol_coaching` match data is organized for comparisons. The desktop app reads the result. The League client identifies the signed-in player. The desktop app writes that player's Riot Match-V5 games to `local_player_matches` and `player_timelines` after fetching them. `player_matches` remains a Challenger link collection when it holds `{ puuid, match_id }` rows.

The live Orange Pi database was not reachable from the environment that wrote this. The layout below is based on the app's current loader, the Challenger counts already stored (45 players, 629 unique matches, 629 timelines, 900 player-match links), and local fixture tests.

Stored Challenger documents may be raw Match-V5 payloads, or collector wrappers that keep the game under `match`, `data`, or a JSON string and the timeline under `timeline`. The loader reads those shapes. A wrapper that contains participants is treated as a match even when a nested timeline is also present.

## Collections

Raw Riot payloads stay in place:

| Collection | Role |
| --- | --- |
| `matches` | Unique Match-V5 (or equivalent) documents, keyed by `matchId` |
| `timelines` | One timeline per `matchId` |
| `players` | Tracked players with `puuid`, Riot ID, rank, and cohort |
| `player_match_links` | One row per tracked player in a stored match |

The app also accepts older names such as `match_details`, `challenger_matches`, and `match_timelines`. If `player_matches` holds full match payloads, those documents are treated as the local player's games. If it holds `{ matchId, puuid }` or `{ match_id, puuid }` rows, they are treated as links. Startup reuses a stored match or timeline whenever the `matchId` is already present, including copies in `matches` and `timelines`, and does not download that payload again. `player_history_meta` stores the last known match id and the match ids already saved for each local player so a later launch can resume an interrupted fetch and only ask Riot for matches newer than that id.

Derived collections used by comparisons:

| Collection | Role |
| --- | --- |
| `match_participants` | One flattened game per tracked participant, with the stats and curves the screens already use |
| `data_catalog` | Counts, stored patches, and the current patch |

`match_participants` is the comparison table. It keeps champion, role, queue, patch, rank, cohort (`challenger`, `peer`, or `local`), and the per-game stats needed for last-game review, trends, and baseline averages. Full timelines stay in `timelines`.

## Deduplication

A match is identified by `metadata.matchId`, then `matchId` / `match_id`, then `platformId_gameId`. Duplicate documents for the same id are collapsed to the most complete copy: participants or frames first, then a stored game version or patch, then an end timestamp.

`--apply` writes `matchId`, `gameVersion`, and `patch` onto the kept raw documents and deletes the extras. Unique indexes then keep later inserts from creating a second copy.

## Patch tracking

`info.gameVersion` values such as `15.24.123.4567` become patch `15.24`. The current patch is, in order:

1. `LOL_CURRENT_PATCH` or `player.current_patch`
2. The newest patch in the local player's games
3. The newest patch in stored comparison matches

A Challenger or same-rank sample uses the current patch when at least 8 games are available. If that sample is thin, the previous stored patch is included. Older patches are used only when neither current nor previous games exist, and the sample is marked stale.

The local player's last finished game and recent-game trends are not dropped for being on an older patch. Patch relevancy applies to the stored baselines those games are compared against.

## Comparison queries

Reusable queries live in `src-tauri/src/compare.rs`:

- last finished game for the local player
- recent games, up to the Last 10 / 20 / 50 windows
- Challenger games for the same champion and role, after patch filtering
- same-rank games for the configured `rank_tier`, after patch filtering

Until peer matches exist, the same-rank sample is empty. The planned rank crawl can write Match-V5 documents to `peer_matches` / `peer_timelines`, or tag players with `rankTier` and `cohort: "peer"`.

## Indexes

| Collection | Index |
| --- | --- |
| `matches` | unique `matchId`; `patch + info.gameEndTimestamp` |
| `timelines` | unique `matchId` |
| `players` | unique `puuid`; `rankTier + cohort` |
| `player_match_links` | unique `matchId + puuid` |
| `match_participants` | unique `matchId + puuid`; cohort/champion/role/patch; player recency; rank/champion/role/patch |

## Organizing a database

Dry run, no writes:

```bash
cargo run --manifest-path src-tauri/Cargo.toml --bin organize-matches
```

Apply indexes, deduplication, patch fields, and `match_participants`:

```bash
cargo run --manifest-path src-tauri/Cargo.toml --bin organize-matches -- --apply
```

The tool reads `MONGODB_URI` and `MONGODB_DATABASE` from the same `.env` locations as the desktop app. A process environment variable can override the file. It opens only `MONGODB_DATABASE` (default `lol_coaching`). It does not open a Discord database. Do not commit the URI.
