//! Finding the GitHub token. The token never leaves this process except in
//! the `Authorization` header to api.github.com, and is never cached on disk
//! by ProjectShelf (the keyring is the OS's own store).

use crate::error::GithubError;
use std::fmt;
use std::io::Write;
use std::process::{Command, Stdio};

/// Keyring attributes used with `secret-tool` (libsecret / Secret Service,
/// served by GNOME Keyring or KWallet).
pub const KEYRING_SERVICE: &str = "projectshelf";
pub const KEYRING_ACCOUNT: &str = "github";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenSource {
    Env(&'static str),
    Keyring,
    GhCli,
}

impl fmt::Display for TokenSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenSource::Env(name) => write!(f, "${name}"),
            TokenSource::Keyring => write!(f, "OS keyring (secret-tool)"),
            TokenSource::GhCli => write!(f, "gh CLI (`gh auth token`)"),
        }
    }
}

/// What kind of token it is, from its prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// `ghp_`: classic personal access token (scopes).
    Classic,
    /// `github_pat_`: fine-grained token. Cannot read user-owned boards.
    FineGrained,
    /// `gho_`: OAuth token, e.g. from `gh auth login` (scopes).
    OAuth,
    Other,
}

impl TokenKind {
    pub fn of(secret: &str) -> Self {
        if secret.starts_with("github_pat_") {
            TokenKind::FineGrained
        } else if secret.starts_with("ghp_") {
            TokenKind::Classic
        } else if secret.starts_with("gho_") {
            TokenKind::OAuth
        } else {
            TokenKind::Other
        }
    }

    pub fn describe(&self) -> &'static str {
        match self {
            TokenKind::Classic => "classic personal access token",
            TokenKind::FineGrained => "fine-grained personal access token",
            TokenKind::OAuth => "OAuth token",
            TokenKind::Other => "token of unknown type",
        }
    }
}

/// A token and where it came from. `Debug` never prints the secret.
#[derive(Clone)]
pub struct Token {
    secret: String,
    pub source: TokenSource,
}

impl Token {
    pub fn new(secret: impl Into<String>, source: TokenSource) -> Self {
        Token {
            secret: secret.into(),
            source,
        }
    }

    pub fn secret(&self) -> &str {
        &self.secret
    }

    pub fn kind(&self) -> TokenKind {
        TokenKind::of(&self.secret)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Token")
            .field("source", &self.source)
            .field("kind", &self.kind())
            .field("secret", &"<redacted>")
            .finish()
    }
}

const ENV_APP: &str = "PROJECTSHELF_GITHUB_TOKEN";
const ENV_GENERIC: [&str; 2] = ["GITHUB_TOKEN", "GH_TOKEN"];

/// Find a token, in this order:
///
/// 1. `$PROJECTSHELF_GITHUB_TOKEN`
/// 2. the OS keyring entry `service=projectshelf account=github`
///    (store one with `projectshelf-board set-token`)
/// 3. `$GITHUB_TOKEN`, then `$GH_TOKEN`
/// 4. `gh auth token`, if the gh CLI is installed and signed in
///
/// The token needs to read the board. GitHub does not let fine-grained
/// tokens read boards owned by a user account (only org-owned ones), so for
/// a personal board use a classic token with `read:project` (add `repo` to
/// see items from private repos), or the gh CLI with the `read:project`
/// scope added.
pub fn find_token() -> Result<Token, GithubError> {
    find_token_with(|k| std::env::var(k).ok(), keyring_lookup, gh_cli_token)
}

/// [`find_token`] with injectable sources, for tests.
pub fn find_token_with(
    env: impl Fn(&str) -> Option<String>,
    keyring: impl Fn() -> Option<String>,
    gh: impl Fn() -> Option<String>,
) -> Result<Token, GithubError> {
    let clean = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    if let Some(t) = clean(env(ENV_APP)) {
        return Ok(Token::new(t, TokenSource::Env(ENV_APP)));
    }
    if let Some(t) = clean(keyring()) {
        return Ok(Token::new(t, TokenSource::Keyring));
    }
    for name in ENV_GENERIC {
        if let Some(t) = clean(env(name)) {
            return Ok(Token::new(t, TokenSource::Env(name)));
        }
    }
    if let Some(t) = clean(gh()) {
        return Ok(Token::new(t, TokenSource::GhCli));
    }
    Err(GithubError::NoToken(format!(
        "Set ${ENV_APP}, run `projectshelf-board set-token`, or sign in with `gh auth login` \
         and `gh auth refresh -s read:project`."
    )))
}

fn run_capture(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

fn keyring_lookup() -> Option<String> {
    run_capture(
        "secret-tool",
        &[
            "lookup",
            "service",
            KEYRING_SERVICE,
            "account",
            KEYRING_ACCOUNT,
        ],
    )
}

fn gh_cli_token() -> Option<String> {
    run_capture("gh", &["auth", "token"])
}

/// Save a token in the OS keyring with `secret-tool store`. The secret is
/// passed on stdin, never on the command line.
pub fn store_token_in_keyring(secret: &str) -> Result<(), GithubError> {
    let mut child = Command::new("secret-tool")
        .args([
            "store",
            "--label=ProjectShelf GitHub token",
            "service",
            KEYRING_SERVICE,
            "account",
            KEYRING_ACCOUNT,
        ])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| {
            std::io::Error::new(
                e.kind(),
                format!("could not run secret-tool ({e}); on Ubuntu/Kubuntu: sudo apt install libsecret-tools"),
            )
        })?;
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(secret.trim().as_bytes())?;
    let status = child.wait()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("secret-tool store failed ({status})")).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn app_env_wins() {
        let t = find_token_with(
            env_of(&[
                ("PROJECTSHELF_GITHUB_TOKEN", "ghp_a"),
                ("GITHUB_TOKEN", "ghp_b"),
            ]),
            || Some("ghp_k".into()),
            || Some("gho_c".into()),
        )
        .unwrap();
        assert_eq!(t.secret(), "ghp_a");
        assert_eq!(t.source, TokenSource::Env("PROJECTSHELF_GITHUB_TOKEN"));
    }

    #[test]
    fn keyring_before_generic_env_and_gh() {
        let t = find_token_with(
            env_of(&[("GITHUB_TOKEN", "ghp_b")]),
            || Some("ghp_k\n".into()),
            || None,
        )
        .unwrap();
        assert_eq!(t.secret(), "ghp_k");
        assert_eq!(t.source, TokenSource::Keyring);
    }

    #[test]
    fn falls_back_to_gh_cli() {
        let t = find_token_with(
            env_of(&[("GITHUB_TOKEN", "  ")]),
            || None,
            || Some("gho_c\n".into()),
        )
        .unwrap();
        assert_eq!(t.secret(), "gho_c");
        assert_eq!(t.source, TokenSource::GhCli);
        assert_eq!(t.kind(), TokenKind::OAuth);
    }

    #[test]
    fn no_token_is_an_error() {
        assert!(matches!(
            find_token_with(env_of(&[]), || None, || None),
            Err(GithubError::NoToken(_))
        ));
    }

    #[test]
    fn debug_redacts_secret() {
        let t = Token::new("ghp_supersecret", TokenSource::GhCli);
        assert!(!format!("{t:?}").contains("supersecret"));
    }

    #[test]
    fn token_kinds() {
        assert_eq!(TokenKind::of("github_pat_x"), TokenKind::FineGrained);
        assert_eq!(TokenKind::of("ghp_x"), TokenKind::Classic);
        assert_eq!(TokenKind::of("gho_x"), TokenKind::OAuth);
        assert_eq!(TokenKind::of("x"), TokenKind::Other);
    }
}
