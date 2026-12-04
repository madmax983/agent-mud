//! Character cards (ADR 0018).
//!
//! A card is the fixed part of a character: how it talks, what it wants
//! and fears, what it keeps to itself, the people it knows and the
//! memories it starts with. It sits in a cast entry as `[cast.<id>.card]`.
//! A human or an AI writes it, and the pack check is its gate. [`import`]
//! turns a community card file into a draft entry.
//!
//! A card in a pack does not change while the world runs. Each mind gets it
//! in the persona part of its system prompt, so the card anchors the
//! character against drift. A mind may later revise its own card only
//! through the Steward (see the roadmap).
//! A card can be used in several worlds, but each mind built from it lives
//! in one world only.

use serde::{Deserialize, Serialize};

use crate::ids::EntityId;

pub mod import;

/// The most lines a card list may hold.
pub const MAX_LINES: usize = 16;

/// The most characters a card line may hold.
pub const MAX_LINE_CHARS: usize = 600;

/// The card of a cast entry (`[cast.<id>.card]`). Trusted pack text.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CardDef {
    /// Sample lines in the character's own voice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub voice: Vec<String>,
    /// What the character wants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wants: Vec<String>,
    /// What the character fears.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fears: Vec<String>,
    /// What the character keeps to itself. Never shown to a player.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    /// The people the character knows, each a cast entry of the same pack.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<RelationDef>,
    /// What the character remembers when the world starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memories: Vec<String>,
}

/// One person a character knows.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RelationDef {
    /// The cast entry it names.
    pub who: EntityId,
    /// What the character thinks of them.
    pub note: String,
}

impl CardDef {
    /// Whether the card holds nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.voice.is_empty()
            && self.wants.is_empty()
            && self.fears.is_empty()
            && self.secrets.is_empty()
            && self.relationships.is_empty()
            && self.memories.is_empty()
    }

    /// The card as prompt text, one section per list that holds a line.
    ///
    /// `name_of` gives the display name of a cast entry. The order of the
    /// sections is fixed, so the same card always renders the same text.
    #[must_use]
    pub fn render(&self, name_of: impl Fn(&EntityId) -> Option<String>) -> String {
        let mut out = Vec::new();
        let mut section = |title: &str, lines: Vec<String>| {
            if !lines.is_empty() {
                let body: Vec<String> = lines.iter().map(|l| format!("- {l}")).collect();
                out.push(format!("{title}\n{}", body.join("\n")));
            }
        };
        section(
            "How you talk (sample lines):",
            self.voice.iter().map(|l| format!("\"{l}\"")).collect(),
        );
        section("What you want:", self.wants.clone());
        section("What you fear:", self.fears.clone());
        section(
            "What you keep to yourself (say it only if you choose to):",
            self.secrets.clone(),
        );
        section(
            "People you know:",
            self.relationships
                .iter()
                .map(|r| {
                    let name = name_of(&r.who).unwrap_or_else(|| r.who.as_str().to_owned());
                    format!("{name}: {}", r.note)
                })
                .collect(),
        );
        section("What you remember:", self.memories.clone());
        out.join("\n\n")
    }

    /// Every problem of the card of cast entry `id`, checked against the
    /// cast ids `known`.
    #[must_use]
    pub fn problems(&self, id: &EntityId, known: impl Fn(&EntityId) -> bool) -> Vec<String> {
        let mut problems = Vec::new();
        let mut list = |field: &str, lines: &[String]| {
            if lines.len() > MAX_LINES {
                problems.push(format!(
                    "cast {id} card {field} has {} lines (at most {MAX_LINES})",
                    lines.len()
                ));
            }
            for l in lines {
                if l.trim().is_empty() {
                    problems.push(format!("cast {id} card {field} has an empty line"));
                } else if l.chars().count() > MAX_LINE_CHARS {
                    problems.push(format!(
                        "cast {id} card {field} has a line over {MAX_LINE_CHARS} characters"
                    ));
                }
            }
        };
        list("voice", &self.voice);
        list("wants", &self.wants);
        list("fears", &self.fears);
        list("secrets", &self.secrets);
        list("memories", &self.memories);
        let notes: Vec<String> = self.relationships.iter().map(|r| r.note.clone()).collect();
        list("relationships", &notes);
        for r in &self.relationships {
            if r.who == *id {
                problems.push(format!("cast {id} card names itself in relationships"));
            } else if !known(&r.who) {
                problems.push(format!(
                    "cast {id} card relationship names unknown cast {:?}",
                    r.who.as_str()
                ));
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests;
