use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("League client is not running")]
    LcuUnavailable { detail: String },
    #[error("Riot API key is not configured")]
    RiotKeyMissing,
    #[error("{0}")]
    Message(String),
    #[error("HTTP {status}: {detail}")]
    Http { status: u16, detail: String },
    #[error("rate limited")]
    RateLimited { retry_after_secs: u64 },
    #[error("could not parse API response")]
    Parse,
    #[error("request failed")]
    Transport,
}

impl ApiError {
    pub fn message(text: impl Into<String>) -> Self {
        Self::Message(text.into())
    }
}

pub type Result<T> = std::result::Result<T, ApiError>;
