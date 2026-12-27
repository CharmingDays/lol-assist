//! Re-export of the shared LCU + Riot API layer.
//! Screen loading stays in `lib.rs`; this module is the call surface for that work.

pub use lol_api::{
    ApiStatus, Availability, ChallengerDataset, ChallengerFetch, LcuClient, LocalPlayerResult,
    LocalPlayerSnapshot, LolApi, RiotApi, RiotClient,
};

pub fn layer() -> LolApi {
    LolApi::from_env()
}
