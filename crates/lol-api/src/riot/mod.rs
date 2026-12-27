pub mod client;
pub mod models;
pub mod rate_limit;
pub mod routing;
pub mod wrapper;

pub use client::{api_key_from_env, RiotClient};
pub use models::*;
pub use rate_limit::{RateLimitConfig, RateLimiter};
pub use routing::{platform_from_env, Platform, RegionalRoute};
pub use wrapper::{PlayerLookup, PlayerMatchBundle, RiotApi};
