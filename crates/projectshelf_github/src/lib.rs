//! Access to a GitHub Projects (v2) board, cached in ProjectShelf's
//! SQLite database.
//!
//! Projects boards are only exposed through GitHub's GraphQL API, so this
//! crate speaks GraphQL over a small blocking HTTP client (`ureq`). It fits the
//! app's threading model: call [`sync_board`] (or [`spawn_sync`]) from a
//! background thread and read the cache from the UI thread.
//!
//! Reading is the default. Changes (Status, the waiting-on-ed label,
//! comments) live in [`write`] and only run when the caller has turned them on.
//!
//! Token lookup order and the fine-grained-token caveat are documented on
//! [`find_token`].

pub mod cache;
pub mod client;
pub mod error;
pub mod model;
pub mod query;
pub mod sync;
pub mod token;
pub mod view;
pub mod write;

pub use cache::*;
pub use client::*;
pub use error::*;
pub use model::*;
pub use sync::*;
pub use token::*;
pub use view::*;
pub use write::*;
