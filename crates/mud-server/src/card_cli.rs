//! `mud card import`: drafts a cast entry from a community character card
//! (ADR 0018). It only prints. Whoever writes the pack, a human or an AI,
//! adds the draft to it; nothing here writes a pack or reaches a running
//! world.

use std::path::Path;

use anyhow::Context as _;
use mud_world::EntityId;
use mud_world::card::import;

/// The draft `cast.toml` entry of the card file at `path`, under cast id
/// `id`, or an id made from the card's name.
///
/// # Errors
/// The file cannot be read, or it is not a card.
pub fn import_card(path: &Path, id: Option<&str>) -> anyhow::Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let draft = import::from_bytes(&bytes).with_context(|| path.display().to_string())?;
    let id = id.map_or_else(|| import::id_for(&draft.name), EntityId::from);
    Ok(draft.to_toml(&id)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_json_card_prints_a_draft_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brann.json");
        std::fs::write(
            &path,
            r#"{"spec":"chara_card_v2","data":{"name":"Brann Ferry","description":"A ferryman."}}"#,
        )
        .unwrap();
        let text = import_card(&path, None).unwrap();
        assert!(text.contains("[cast.brann_ferry]"), "{text}");
        let text = import_card(&path, Some("ferryman")).unwrap();
        assert!(text.contains("[cast.ferryman]"), "{text}");
    }

    #[test]
    fn a_missing_or_bad_file_says_which() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("none.json");
        assert!(format!("{:#}", import_card(&missing, None).unwrap_err()).contains("none.json"));
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, "[1]").unwrap();
        let e = format!("{:#}", import_card(&bad, None).unwrap_err());
        assert!(
            e.contains("bad.json") && e.contains("not a character card"),
            "{e}"
        );
    }
}
