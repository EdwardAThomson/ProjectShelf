use thiserror::Error;

#[derive(Error, Debug)]
pub enum GithubError {
    #[error("no GitHub token found. {0}")]
    NoToken(String),
    #[error("GitHub rejected the token (HTTP {status}): {message}")]
    Auth { status: u16, message: String },
    #[error("GitHub rate limit reached; it resets at {reset}")]
    RateLimited { reset: String },
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("GraphQL error: {0}")]
    GraphQl(String),
    #[error("board {0} was not found, or this token cannot see it. {hint}", hint = FINE_GRAINED_HINT)]
    BoardNotFound(String),
    #[error("unexpected response from GitHub: {0}")]
    Decode(String),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

/// Shown whenever a board can't be read, because this is the usual cause.
pub const FINE_GRAINED_HINT: &str = "Fine-grained tokens (github_pat_...) cannot read boards owned by a \
user account; use a classic token with the read:project scope (plus repo to see items in private repos), \
or the gh CLI after `gh auth refresh -s read:project`.";
