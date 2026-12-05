//! The lorebook of a pack (ADR 0020): what the world's characters know.
//!
//! A pack may ship `lore.toml`. Each entry has keys, a text, and who knows
//! it: listed cast, everyone, or anyone who stands in one of its rooms. A
//! wake carries an entry only when the entity knows it and the wake's
//! events name one of its keys ([`lore_take`]). A character learns an entry
//! by hearing it said in its room ([`lore_learns`]), so a rumour travels
//! only as fast as someone walks it. Both kernels are proved in
//! `formal/verus/src/lore.rs`.
//!
//! Lore text is the pack author's, as a persona is. It never reaches a
//! view, and who knows what lives in [`crate::state::WorldState`], which no
//! view shows.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{EntityId, LoreId, RoomId};

/// The most keys one entry has.
pub const MAX_KEYS: usize = 8;
/// The most characters of one key.
pub const MAX_KEY_CHARS: usize = 40;
/// The most characters of one entry's text. A wake carries at most
/// [`MAX_LORE_CHARS`], so every entry fits one wake.
pub const MAX_TEXT_CHARS: usize = 600;

// mirror-begin lore_consts
/// The most lore entries one wake carries.
pub const MAX_LORE_ENTRIES: usize = 4;
/// The most characters of lore text one wake carries.
pub const MAX_LORE_CHARS: u32 = 1200;
// mirror-end lore_consts

// mirror-begin lore_take
/// Whether a wake takes one more lore entry: the entity knows it, the
/// wake names it by a key, fewer than `max_entries` are taken, and its
/// `cost` in characters fits what `used` leaves of `max_chars`.
#[must_use]
pub const fn lore_take(
    known: bool,
    named: bool,
    cost: u32,
    used: u32,
    taken: usize,
    max_chars: u32,
    max_entries: usize,
) -> bool {
    known && named && taken < max_entries && cost <= max_chars && used <= max_chars - cost
}
// mirror-end lore_take

// mirror-begin lore_learns
/// Whether a hearer learns an entry from one line of speech: the speaker
/// knows it, the entry spreads, the line names it by a key, and the
/// hearer stands in the speaker's room and is not a mob.
#[must_use]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "each flag is one fact of the proved rule"
)]
pub const fn lore_learns(
    speaker_knows: bool,
    spreads: bool,
    named: bool,
    same_room: bool,
    hearer_is_mob: bool,
) -> bool {
    speaker_knows && spreads && named && same_room && !hearer_is_mob
}
// mirror-end lore_learns

/// One entry of `lore.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreDef {
    /// The words that name it, matched as whole words and without case.
    pub keys: Vec<String>,
    /// What a character knows of it.
    pub text: String,
    /// The cast that knows it from the start.
    #[serde(default)]
    pub known_by: Vec<EntityId>,
    /// Everyone knows it: common knowledge.
    #[serde(default)]
    pub everyone: bool,
    /// Anyone who stands in one of these rooms knows it, while there: a
    /// plaque on the wall, or what every local knows.
    #[serde(default)]
    pub rooms: Vec<RoomId>,
    /// Whether saying it in a room teaches it to those who hear. A secret
    /// a character keeps even when it speaks of it does not spread.
    #[serde(default = "yes")]
    pub spreads: bool,
}

const fn yes() -> bool {
    true
}

/// The raw `lore.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreFile {
    /// The entries, by id.
    #[serde(default)]
    pub lore: BTreeMap<LoreId, LoreDef>,
}

impl LoreDef {
    /// The entry with its keys trimmed and in lower case.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        for k in &mut self.keys {
            *k = k.trim().to_lowercase();
        }
        self
    }

    /// What is wrong with the entry `id`. `cast` and `room` say whether an
    /// id exists in the pack.
    #[must_use]
    pub fn problems(
        &self,
        id: &LoreId,
        cast: impl Fn(&EntityId) -> bool,
        room: impl Fn(&RoomId) -> bool,
    ) -> Vec<String> {
        let mut out = Vec::new();
        if self.keys.is_empty() || self.keys.len() > MAX_KEYS {
            out.push(format!("lore {id} needs 1 to {MAX_KEYS} keys"));
        }
        for k in &self.keys {
            let n = k.chars().count();
            if n == 0 || n > MAX_KEY_CHARS || !k.chars().any(char::is_alphanumeric) {
                out.push(format!(
                    "lore {id} key {k:?} needs 1 to {MAX_KEY_CHARS} characters and a letter or digit"
                ));
            }
        }
        let n = self.text.trim().chars().count();
        if n == 0 || n > MAX_TEXT_CHARS {
            out.push(format!(
                "lore {id} text needs 1 to {MAX_TEXT_CHARS} characters"
            ));
        }
        for e in &self.known_by {
            if !cast(e) {
                out.push(format!(
                    "lore {id} known_by names unknown cast {:?}",
                    e.as_str()
                ));
            }
        }
        for r in &self.rooms {
            if !room(r) {
                out.push(format!("lore {id} names unknown room {:?}", r.as_str()));
            }
        }
        if !self.everyone && self.known_by.is_empty() && self.rooms.is_empty() {
            out.push(format!(
                "lore {id} is known by nobody: set everyone, known_by or rooms"
            ));
        }
        out
    }

    /// Whether `text`, already in lower case, names the entry by one of its
    /// keys.
    #[must_use]
    pub fn named_in(&self, text: &str) -> bool {
        self.keys.iter().any(|k| names_word(text, k))
    }

    /// The characters of its text, as a wake counts them.
    #[must_use]
    pub fn cost(&self) -> u32 {
        u32::try_from(self.text.chars().count()).unwrap_or(u32::MAX)
    }
}

/// Whether `key` occurs in `text` as whole words: no letter or digit
/// touches it on either side. Both are in lower case.
#[must_use]
pub fn names_word(text: &str, key: &str) -> bool {
    if key.is_empty() {
        return false;
    }
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    text.match_indices(key).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + key.len()..].chars().next();
        !word(before) && !word(after)
    })
}

/// One entry as a wake carries it: the pack's text, data only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreView {
    /// The entry.
    pub id: LoreId,
    /// What the character knows of it.
    pub text: String,
}

#[cfg(test)]
mod tests;
