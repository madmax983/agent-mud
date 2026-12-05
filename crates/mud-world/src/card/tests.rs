use super::import::{self, ImportError};
use super::*;

fn card() -> CardDef {
    CardDef {
        voice: vec!["ale's a silver.".into()],
        wants: vec!["Keep the Flagon.".into()],
        fears: vec!["Fire.".into()],
        secrets: vec!["She owes Vich ten silver.".into()],
        relationships: vec![RelationDef {
            who: EntityId::from("torin"),
            note: "Fair, and pays on time.".into(),
        }],
        memories: vec!["The grate was sealed after the flood.".into()],
    }
}

fn names(id: &EntityId) -> Option<String> {
    (id.as_str() == "torin").then(|| "Torin".to_owned())
}

#[test]
fn render_keeps_a_fixed_section_order() {
    let text = card().render(names);
    let order = [
        "How you talk",
        "\"ale's a silver.\"",
        "What you want:\n- Keep the Flagon.",
        "What you fear:\n- Fire.",
        "What you keep to yourself",
        "People you know:\n- Torin: Fair, and pays on time.",
        "What you remember:\n- The grate was sealed after the flood.",
    ];
    let mut at = 0;
    for part in order {
        let i = text[at..]
            .find(part)
            .unwrap_or_else(|| panic!("{part} in {text}"));
        at += i + part.len();
    }
}

#[test]
fn render_skips_empty_sections() {
    assert_eq!(CardDef::default().render(names), "");
    let only = CardDef {
        memories: vec!["A memory.".into()],
        ..CardDef::default()
    };
    assert_eq!(only.render(names), "What you remember:\n- A memory.");
}

#[test]
fn render_falls_back_to_the_id_for_an_unnamed_entry() {
    let c = CardDef {
        relationships: vec![RelationDef {
            who: EntityId::from("nobody"),
            note: "Odd.".into(),
        }],
        ..CardDef::default()
    };
    assert_eq!(c.render(names), "People you know:\n- nobody: Odd.");
}

#[test]
fn a_good_card_has_no_problems() {
    let id = EntityId::from("marta");
    assert_eq!(
        card().problems(&id, |e| e.as_str() == "torin"),
        Vec::<String>::new()
    );
}

#[test]
fn problems_name_unknown_and_self_relationships() {
    let id = EntityId::from("marta");
    let mut c = card();
    c.relationships.push(RelationDef {
        who: id.clone(),
        note: "Me.".into(),
    });
    let p = c.problems(&id, |_| false);
    assert!(
        p.iter().any(|m| m.contains("unknown cast \"torin\"")),
        "{p:?}"
    );
    assert!(p.iter().any(|m| m.contains("names itself")), "{p:?}");
}

#[test]
fn problems_bound_lines_and_their_length() {
    let id = EntityId::from("marta");
    let c = CardDef {
        memories: vec!["m".into(); MAX_LINES + 1],
        wants: vec!["x".repeat(MAX_LINE_CHARS + 1), "  ".into()],
        ..CardDef::default()
    };
    let p = c.problems(&id, |_| true);
    assert!(
        p.iter().any(|m| m.contains("memories has 17 lines")),
        "{p:?}"
    );
    assert!(p.iter().any(|m| m.contains("over 600")), "{p:?}");
    assert!(p.iter().any(|m| m.contains("empty line")), "{p:?}");
    let edge = CardDef {
        memories: vec!["m".into(); MAX_LINES],
        wants: vec!["x".repeat(MAX_LINE_CHARS)],
        ..CardDef::default()
    };
    assert!(
        edge.problems(&id, |_| true).is_empty(),
        "the bounds are inclusive"
    );
}

#[test]
fn unknown_card_fields_fail_to_parse() {
    let e = toml::from_str::<CardDef>("mood = \"grim\"").unwrap_err();
    assert!(e.to_string().contains("mood"), "{e}");
}

// ------------------------------------------------------------ import

fn v2() -> serde_json::Value {
    serde_json::json!({
        "spec": "chara_card_v2",
        "spec_version": "2.0",
        "data": {
            "name": "Brann",
            "description": "{{char}} is a ferryman who distrusts {{user}}.",
            "personality": "Gruff.",
            "scenario": "",
            "first_mes": "Fare's two coins.",
            "mes_example": "<START>\n{{user}}: Hello\n{{char}}: Two coins, {{user}}.\nBrann: No credit.\n{{char}}:   ",
            "tags": ["river"],
            "character_book": { "entries": [
                { "keys": ["River", " ford "], "content": "{{char}} knows every ford." },
                { "keys": ["toll"], "content": "Off.", "enabled": false },
                { "keys": ["^b.*"], "content": "Regex.", "use_regex": true },
                { "keys": ["!!"], "content": "No word." }
            ] }
        }
    })
}

#[test]
fn a_v2_card_maps_persona_and_voice_and_lists_what_it_drops() {
    let d = import::from_json(&v2()).unwrap();
    assert_eq!(d.name, "Brann");
    assert_eq!(
        d.persona,
        "Brann is a ferryman who distrusts a stranger.\n\nGruff."
    );
    assert_eq!(d.card.voice, ["Two coins, a stranger.", "No credit."]);
    assert_eq!(
        d.dropped,
        [
            "first_mes",
            "tags",
            "character_book (3 of 4 entries: disabled, regex keys or empty)"
        ]
    );
    assert_eq!(d.lore.len(), 1);
    assert_eq!(d.lore[0].keys, ["river", "ford"]);
    assert_eq!(d.lore[0].text, "Brann knows every ford.");
}

#[test]
fn a_v1_card_has_its_fields_at_the_top() {
    let v = serde_json::json!({ "name": "Ilse", "description": "A healer." });
    let d = import::from_json(&v).unwrap();
    assert_eq!((d.name.as_str(), d.persona.as_str()), ("Ilse", "A healer."));
    assert!(d.card.is_empty() && d.dropped.is_empty());
}

#[test]
fn json_that_is_not_a_card_is_refused() {
    let bad = |v: serde_json::Value| import::from_json(&v).unwrap_err();
    assert_eq!(
        bad(serde_json::json!([1])),
        ImportError::NotACard("not an object")
    );
    assert_eq!(
        bad(serde_json::json!({ "description": "x" })),
        ImportError::NotACard("no name")
    );
    assert_eq!(
        bad(serde_json::json!({ "spec": "chara_card_v9", "data": {} })),
        ImportError::NotACard("an unknown spec")
    );
    assert_eq!(
        bad(serde_json::json!({ "spec": "chara_card_v3" })),
        ImportError::NotACard("a spec with no data object")
    );
    assert!(matches!(
        import::from_bytes(b"{nope"),
        Err(ImportError::Json(_))
    ));
}

/// A PNG with one `tEXt` chunk per `(key, json)`, then `IEND`. The CRCs
/// are zero: the importer does not read them.
fn png(chunks: &[(&str, &serde_json::Value)]) -> Vec<u8> {
    use base64::Engine as _;
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut push = |kind: &[u8], data: &[u8]| {
        out.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
        out.extend(kind);
        out.extend(data);
        out.extend([0u8; 4]);
    };
    push(b"IHDR", &[0u8; 13]);
    for (key, json) in chunks {
        let b64 = base64::engine::general_purpose::STANDARD.encode(json.to_string());
        let mut data = key.as_bytes().to_vec();
        data.push(0);
        data.extend(b64.as_bytes());
        push(b"tEXt", &data);
    }
    push(b"IEND", &[]);
    out
}

#[test]
fn a_png_card_prefers_its_ccv3_chunk() {
    let v3 = serde_json::json!({
        "spec": "chara_card_v3",
        "data": { "name": "Brann the Third", "description": "V3." }
    });
    let d = import::from_bytes(&png(&[("chara", &v2()), ("ccv3", &v3)])).unwrap();
    assert_eq!(d.name, "Brann the Third");
    let d = import::from_bytes(&png(&[("chara", &v2())])).unwrap();
    assert_eq!(d.name, "Brann");
}

#[test]
fn a_png_with_no_card_or_cut_short_is_refused() {
    assert_eq!(import::from_bytes(&png(&[])), Err(ImportError::NoCardChunk));
    let mut cut = png(&[("chara", &v2())]);
    cut.truncate(40);
    assert_eq!(import::from_bytes(&cut), Err(ImportError::Truncated));
}

#[test]
fn a_draft_renders_as_a_cast_entry_that_parses_back() {
    let d = import::from_json(&v2()).unwrap();
    let text = d.to_toml(&EntityId::from("brann")).unwrap();
    assert!(
        text.starts_with("# A draft from a character card."),
        "{text}"
    );
    assert!(text.contains(
        "# Left out: first_mes, tags, character_book (3 of 4 entries: disabled, regex keys or empty)"
    ));
    // The lorebook is drafted for lore.toml, known only to this character.
    assert!(
        text.contains("\n# lore.toml: the card's lorebook"),
        "{text}"
    );
    let lore = &text[text.find("[lore.").expect("a lore section")..];
    let lore: toml::Table = toml::from_str(lore).unwrap();
    let pack = crate::WorldPack::crypt_v01().unwrap();
    let entry: crate::lore::LoreDef = lore["lore"]["brann_1"].clone().try_into().unwrap();
    assert_eq!(entry.known_by, [EntityId::from("brann")]);
    assert_eq!(entry.keys, ["river", "ford"]);
    assert_eq!(
        entry.problems(
            &crate::LoreId::from("brann_1"),
            |_| true,
            |r| pack.rooms.contains_key(r)
        ),
        Vec::<String>::new(),
        "a drafted entry passes the pack check once brann is cast"
    );
    let v: toml::Table = toml::from_str(&text).unwrap();
    let entry = &v["cast"]["brann"];
    assert_eq!(entry["name"].as_str(), Some("Brann"));
    let card: CardDef = entry["card"].clone().try_into().unwrap();
    assert_eq!(card, d.card);
}

#[test]
fn ids_come_from_names() {
    assert_eq!(
        import::id_for("Brann the Ferryman").as_str(),
        "brann_the_ferryman"
    );
    assert_eq!(import::id_for("  Ölaf!! 2 ").as_str(), "laf_2");
    assert_eq!(import::id_for("???").as_str(), "character");
}

// ------------------------------------------------------------ edits

fn edit(list: CardList, add: &[&str], drop: &[&str]) -> CardEdit {
    CardEdit {
        list,
        add: add.iter().map(|s| (*s).to_owned()).collect(),
        drop: drop.iter().map(|s| (*s).to_owned()).collect(),
    }
}

#[test]
fn an_edit_drops_then_adds() {
    let mut c = card();
    c.apply(&edit(CardList::Fears, &["The grate."], &["Fire."]))
        .unwrap();
    assert_eq!(c.fears, ["The grate."]);
    c.apply(&edit(CardList::Memories, &["A second."], &[]))
        .unwrap();
    assert_eq!(c.memories.len(), 2);
    assert_eq!(c.list(CardList::Memories)[1], "A second.");
}

#[test]
fn a_bad_edit_leaves_the_card_as_it_was() {
    let before = card();
    let mut c = before.clone();
    let err = |c: &mut CardDef, e: CardEdit| c.apply(&e).unwrap_err();
    assert_eq!(
        err(&mut c, edit(CardList::Wants, &[], &[])),
        CardEditError::Empty
    );
    assert_eq!(
        err(&mut c, edit(CardList::Wants, &["New."], &["Not a line."])),
        CardEditError::NotThere("Not a line.".into())
    );
    assert_eq!(
        err(&mut c, edit(CardList::Fears, &["Fire."], &[])),
        CardEditError::AlreadyThere("Fire.".into())
    );
    let long = "x".repeat(MAX_LINE_CHARS + 1);
    assert!(matches!(
        err(&mut c, edit(CardList::Voice, &[&long], &[])),
        CardEditError::Bounds(_)
    ));
    let full = CardDef {
        memories: vec!["m".into(); MAX_LINES],
        ..CardDef::default()
    };
    let mut f = full.clone();
    assert!(matches!(
        err(&mut f, edit(CardList::Memories, &["one more"], &[])),
        CardEditError::Bounds(_)
    ));
    assert_eq!(c, before);
    assert_eq!(f, full);
}

#[test]
fn revised_skips_an_edit_that_no_longer_applies() {
    let edits = [
        edit(CardList::Fears, &[], &["Gone from the pack."]),
        edit(CardList::Wants, &["Peace."], &[]),
    ];
    let c = card().revised(&edits);
    assert_eq!(c.fears, ["Fire."]);
    assert_eq!(c.wants, ["Keep the Flagon.", "Peace."]);
}

#[test]
fn every_list_has_its_cast_toml_name() {
    let names: Vec<&str> = CardList::ALL.iter().map(|l| l.name()).collect();
    assert_eq!(names, ["voice", "wants", "fears", "secrets", "memories"]);
    let e: CardEdit = serde_json::from_str(r#"{"list":"memories","add":["x"]}"#).unwrap();
    assert_eq!(e.list, CardList::Memories);
    assert!(serde_json::from_str::<CardEdit>(r#"{"list":"relationships"}"#).is_err());
}
