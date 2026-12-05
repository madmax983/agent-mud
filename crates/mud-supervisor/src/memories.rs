//! What a mind remembers of a player (ADR 0024).
//!
//! A player asks a character what it remembers of them. The answer comes
//! from the character's own lg memory, read with the owner `recall`
//! request: no model call, and nothing written. Only the hits that name
//! the player come back, so a player sees what the character remembers of
//! them, and nothing the character keeps about anyone else.
//!
//! An lg before the `recall` request (littleguy ADR 0061) answers with an
//! error. The MUD then reads the character's notes, and keeps those that
//! name the player.

use std::time::Duration;

use thiserror::Error;

use crate::littleguy::owner::{LgLink, OwnerRequest, OwnerResponse};

/// The most hits one recall asks for, before the name filter.
pub const MAX_HITS: u64 = 20;

/// The longest text shown of one memory, in characters.
pub const MAX_TEXT_CHARS: usize = 400;

/// How long a recall may take.
pub const RECALL_TIMEOUT: Duration = Duration::from_secs(15);

/// One thing a character remembers that names the player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered {
    /// `fact`, `episode`, `note` and the like.
    pub kind: String,
    /// What the memory holds. It can hold player text: show it as text.
    pub text: String,
    /// Whether it is still current: a fact not replaced since.
    pub current: bool,
}

/// Why no memories came back.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MemoriesError {
    /// The character's lg keeps no memory now, and says why.
    #[error("{0}")]
    Off(String),
    /// lg failed, or did not answer in time.
    #[error("{0}")]
    Failed(String),
}

/// Whether `text` names `name`: the name, any case, not inside a longer
/// word. `Ada` names "ada's hammer" but not "Adam".
#[must_use]
pub fn mentions(text: &str, name: &str) -> bool {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return false;
    }
    let text = text.to_lowercase();
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    text.match_indices(&name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        !word(before) && !word(after)
    })
}

/// `text`, cut to [`MAX_TEXT_CHARS`].
fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_TEXT_CHARS {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(MAX_TEXT_CHARS).collect();
    out.push('…');
    out
}

/// Whether lg's error says that it does not know the `recall` request.
fn unknown_request(message: &str) -> bool {
    message.contains("unknown variant") || message.contains("`recall`")
}

/// What the lg behind `link` remembers of the player `name`: the hits of
/// a recall that name them, best first.
///
/// # Errors
/// [`MemoriesError::Off`] when lg keeps no memory, and
/// [`MemoriesError::Failed`] when it fails or does not answer.
pub async fn of(link: &LgLink, name: &str) -> Result<Vec<Remembered>, MemoriesError> {
    let ask = OwnerRequest::Recall {
        query: name.to_owned(),
        what: None,
        limit: Some(MAX_HITS),
    };
    let failed = |e: crate::littleguy::owner::OwnerError| MemoriesError::Failed(e.to_string());
    match link.request(&ask, RECALL_TIMEOUT).await.map_err(failed)? {
        OwnerResponse::Recalled { hits } => Ok(hits
            .into_iter()
            .filter(|h| mentions(&h.text, name))
            .map(|h| Remembered {
                kind: h.kind,
                text: cut(&h.text),
                current: h.current,
            })
            .collect()),
        OwnerResponse::Off { message } => Err(MemoriesError::Off(message)),
        OwnerResponse::Error { message } if unknown_request(&message) => {
            from_notes(link, name).await
        }
        OwnerResponse::Error { message } => Err(MemoriesError::Failed(message)),
        other => Err(MemoriesError::Failed(format!(
            "lg answered a recall with {other:?}"
        ))),
    }
}

/// The notes of an lg before `recall` that name the player.
async fn from_notes(link: &LgLink, name: &str) -> Result<Vec<Remembered>, MemoriesError> {
    let failed = |e: crate::littleguy::owner::OwnerError| MemoriesError::Failed(e.to_string());
    match link
        .request(&OwnerRequest::Notes, RECALL_TIMEOUT)
        .await
        .map_err(failed)?
    {
        OwnerResponse::Notes { notes } => Ok(notes
            .into_iter()
            .filter(|n| mentions(&n.text, name) || mentions(&n.name, name))
            .map(|n| Remembered {
                kind: "note".into(),
                text: cut(&n.text),
                current: true,
            })
            .collect()),
        OwnerResponse::Off { message } => Err(MemoriesError::Off(message)),
        OwnerResponse::Error { message } => Err(MemoriesError::Failed(message)),
        other => Err(MemoriesError::Failed(format!(
            "lg answered notes with {other:?}"
        ))),
    }
}

#[cfg(test)]
mod tests;
