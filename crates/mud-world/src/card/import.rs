//! Drafts a card from a community character card file (ADR 0018).
//!
//! The community formats are the V1, V2 and V3 character card specs: a
//! JSON file, or a PNG that carries the JSON in a `tEXt` chunk (`ccv3`
//! for V3, `chara` for V1 and V2, both base64). The importer maps what the
//! world can use and lists what it drops. Its output is a draft: its author,
//! a human or an AI, fills in the room, the kind and the mind, and only
//! then puts it in a pack, where the pack check validates it. Nothing here runs at play time.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use thiserror::Error;

use super::{CardDef, MAX_LINE_CHARS, MAX_LINES};
use crate::ids::EntityId;

/// The eight bytes every PNG starts with.
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Why a card file did not import.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ImportError {
    /// A PNG holds no `ccv3` or `chara` text chunk.
    #[error("the PNG carries no character card (no ccv3 or chara text chunk)")]
    NoCardChunk,
    /// A PNG chunk runs past the end of the file.
    #[error("the PNG is cut short")]
    Truncated,
    /// The chunk is not base64.
    #[error("the card chunk is not base64: {0}")]
    Base64(String),
    /// The file is not JSON.
    #[error("the card is not JSON: {0}")]
    Json(String),
    /// The JSON is not a character card.
    #[error("the JSON is not a character card: {0}")]
    NotACard(&'static str),
}

/// A card drafted from a file, for its author to complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardDraft {
    /// The character's name.
    pub name: String,
    /// The persona text: description, personality and scenario.
    pub persona: String,
    /// The card fields the file could fill.
    pub card: CardDef,
    /// The entries of the card's lorebook (`character_book`) the draft
    /// keeps (ADR 0020): plain keys and a text. Their `known_by` is filled
    /// with the cast id when the draft is printed.
    pub lore: Vec<crate::lore::LoreDef>,
    /// The fields of the file that the draft leaves out, by name.
    pub dropped: Vec<String>,
}

/// Drafts a card from the bytes of a PNG or JSON card file.
///
/// # Errors
/// The file is not a card, or its PNG or JSON is broken.
pub fn from_bytes(bytes: &[u8]) -> Result<CardDraft, ImportError> {
    let json = if bytes.starts_with(PNG_SIGNATURE) {
        let text = card_chunk(bytes)?;
        STANDARD
            .decode(text.trim())
            .map_err(|e| ImportError::Base64(e.to_string()))?
    } else {
        bytes.to_vec()
    };
    let v: Value = serde_json::from_slice(&json).map_err(|e| ImportError::Json(e.to_string()))?;
    from_json(&v)
}

/// The base64 text of the card chunk of a PNG: `ccv3` wins over `chara`,
/// as the V3 spec says.
fn card_chunk(png: &[u8]) -> Result<String, ImportError> {
    let mut at = PNG_SIGNATURE.len();
    let mut chara = None;
    while at < png.len() {
        let head = png.get(at..at + 8).ok_or(ImportError::Truncated)?;
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let kind = &head[4..8];
        let data = png
            .get(at + 8..at + 8 + len)
            .ok_or(ImportError::Truncated)?;
        if kind == b"tEXt"
            && let Some(nul) = data.iter().position(|b| *b == 0)
        {
            let (key, text) = (&data[..nul], &data[nul + 1..]);
            let text = String::from_utf8_lossy(text).into_owned();
            match key {
                b"ccv3" => return Ok(text),
                b"chara" => chara = Some(text),
                _ => {}
            }
        }
        if kind == b"IEND" {
            break;
        }
        // Length, type, data, then a four-byte CRC.
        at += 12 + len;
    }
    chara.ok_or(ImportError::NoCardChunk)
}

/// The string field `key` of `obj`, trimmed; empty when absent.
fn text(obj: &Value, key: &str) -> String {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_owned()
}

/// Replaces the card macros: `{{char}}` is the character, `{{user}}` is
/// whoever it talks to.
fn macros(s: &str, name: &str) -> String {
    let mut out = s.to_owned();
    for (from, to) in [
        ("{{char}}", name),
        ("{{Char}}", name),
        ("<BOT>", name),
        ("{{user}}", "a stranger"),
        ("{{User}}", "a stranger"),
        ("<USER>", "a stranger"),
    ] {
        out = out.replace(from, to);
    }
    out
}

/// Cuts a line to [`MAX_LINE_CHARS`] characters.
fn cap(line: &str) -> String {
    line.chars().take(MAX_LINE_CHARS).collect()
}

/// The lines of an example-dialogue block that the character speaks,
/// without their speaker prefix.
fn voice_lines(examples: &str, name: &str) -> Vec<String> {
    let prefixes = ["{{char}}:".to_owned(), format!("{name}:")];
    examples
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            prefixes
                .iter()
                .find_map(|p| l.strip_prefix(p.as_str()))
                .map(str::trim)
        })
        .filter(|l| !l.is_empty())
        .map(|l| cap(&macros(l, name)))
        .take(MAX_LINES)
        .collect()
}

/// Drafts a card from parsed card JSON of any spec version.
///
/// # Errors
/// The JSON is not a character card.
pub fn from_json(v: &Value) -> Result<CardDraft, ImportError> {
    let obj = v
        .as_object()
        .ok_or(ImportError::NotACard("not an object"))?;
    // V2 and V3 wrap the fields in `data`; V1 has them at the top.
    let data = match obj.get("spec").and_then(Value::as_str) {
        Some("chara_card_v2" | "chara_card_v3") => v
            .get("data")
            .filter(|d| d.is_object())
            .ok_or(ImportError::NotACard("a spec with no data object"))?,
        Some(_) => return Err(ImportError::NotACard("an unknown spec")),
        None => v,
    };
    let name = text(data, "name");
    if name.is_empty() {
        return Err(ImportError::NotACard("no name"));
    }
    let persona = ["description", "personality", "scenario"]
        .iter()
        .map(|k| macros(&text(data, k), &name))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let card = CardDef {
        voice: voice_lines(&text(data, "mes_example"), &name),
        ..CardDef::default()
    };
    let mut dropped = Vec::new();
    for key in [
        "first_mes",
        "alternate_greetings",
        "group_only_greetings",
        "system_prompt",
        "post_history_instructions",
        "creator_notes",
        "tags",
        "assets",
    ] {
        if data.get(key).is_some_and(is_filled) {
            dropped.push(key.to_owned());
        }
    }
    let entries = data
        .get("character_book")
        .and_then(|b| b.get("entries"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let lore: Vec<_> = entries
        .iter()
        .filter_map(|e| lore_entry(e, &name))
        .collect();
    let skipped = entries.len() - lore.len();
    if skipped > 0 {
        dropped.push(format!(
            "character_book ({skipped} of {} entries: disabled, regex keys or empty)",
            entries.len()
        ));
    }
    Ok(CardDraft {
        name,
        persona,
        card,
        lore,
        dropped,
    })
}

/// One `character_book` entry as a lore draft: an enabled entry with plain
/// keys and a text. A regex key cannot be matched as a word, so an entry
/// with `use_regex` is left out.
fn lore_entry(e: &Value, name: &str) -> Option<crate::lore::LoreDef> {
    let off = e.get("enabled").and_then(Value::as_bool) == Some(false);
    let regex = e.get("use_regex").and_then(Value::as_bool) == Some(true);
    let keys: Vec<String> = e
        .get("keys")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|k| k.trim().to_lowercase())
        .filter(|k| k.chars().any(char::is_alphanumeric))
        .take(crate::lore::MAX_KEYS)
        .collect();
    let text = macros(&text(e, "content"), name);
    if off || regex || keys.is_empty() || text.is_empty() {
        return None;
    }
    Some(crate::lore::LoreDef {
        keys,
        text,
        known_by: Vec::new(),
        everyone: false,
        rooms: Vec::new(),
        spreads: true,
    })
}

/// Whether a JSON value holds anything.
fn is_filled(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        Value::Bool(_) | Value::Number(_) => true,
    }
}

impl CardDraft {
    /// The draft as a `cast.toml` entry for cast id `id`, with comments
    /// that say what its author must add and what the import left out.
    ///
    /// # Errors
    /// The draft does not serialize (it always does for valid strings).
    pub fn to_toml(&self, id: &EntityId) -> Result<String, toml::ser::Error> {
        let mut entry = toml::Table::new();
        entry.insert("name".into(), self.name.clone().into());
        entry.insert("persona".into(), self.persona.clone().into());
        if !self.card.is_empty() {
            entry.insert("card".into(), toml::Value::try_from(&self.card)?);
        }
        let mut cast = toml::Table::new();
        cast.insert(id.as_str().to_owned(), entry.into());
        let mut root = toml::Table::new();
        root.insert("cast".into(), cast.into());
        let mut out = String::from(
            "# A draft from a character card. Review every line before it goes in a\n\
             # pack. Add kind, room, attrs, goal and [cast.<id>.mind], and fill the\n\
             # card's wants, fears, secrets, relationships and memories.\n",
        );
        if !self.dropped.is_empty() {
            out.push_str("# Left out: ");
            out.push_str(&self.dropped.join(", "));
            out.push('\n');
        }
        out.push_str(&toml::to_string(&root)?);
        if !self.lore.is_empty() {
            let lore: toml::Table = self
                .lore
                .iter()
                .enumerate()
                .map(|(n, d)| {
                    let d = crate::lore::LoreDef {
                        known_by: vec![id.clone()],
                        ..d.clone()
                    };
                    Ok((format!("{id}_{}", n + 1), toml::Value::try_from(&d)?))
                })
                .collect::<Result<_, toml::ser::Error>>()?;
            let mut root = toml::Table::new();
            root.insert("lore".into(), lore.into());
            out.push_str(
                "\n# lore.toml: the card's lorebook (ADR 0020), known only to this\n\
                 # character. Put these entries in the pack's lore.toml. Set\n\
                 # everyone = true for common knowledge, or spreads = false for a\n\
                 # secret, and keep each text within 600 characters.\n",
            );
            out.push_str(&toml::to_string(&root)?);
        }
        Ok(out)
    }
}

/// A cast id from a display name: lowercase letters, digits and `_`.
#[must_use]
pub fn id_for(name: &str) -> EntityId {
    let mut id = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('_') {
            id.push('_');
        }
    }
    let id = id.trim_end_matches('_');
    EntityId::from(if id.is_empty() { "character" } else { id })
}
