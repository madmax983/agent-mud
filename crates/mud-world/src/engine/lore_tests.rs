//! The lorebook in play (ADR 0020).

use std::fmt::Write as _;
use std::sync::Arc;

use super::*;
use crate::ids::LoreId;

fn world() -> World {
    World::new(Arc::new(WorldPack::crypt_v01().unwrap()), 42)
}

fn id(s: &str) -> EntityId {
    EntityId::from(s)
}

/// Puts an entity somewhere, in the world, for setup.
fn place(w: &mut World, who: &str, room: &str) {
    let e = w.state.entities.get_mut(&id(who)).unwrap();
    e.room = RoomId::from(room);
    e.online = true;
}

fn say(w: &mut World, who: &str, line: &str) {
    let r = w.execute(&id(who), &format!("say {line}"), 1_000);
    assert!(r.ok, "{r:?}");
}

fn ids(v: &[crate::lore::LoreView]) -> Vec<&str> {
    v.iter().map(|l| l.id.as_str()).collect()
}

fn knows(w: &World, who: &str, entry: &str) -> bool {
    w.knows_lore(&id(who), &LoreId::from(entry))
}

#[test]
fn a_wake_carries_only_entries_its_entity_knows_and_names() {
    let w = world();
    assert_eq!(
        ids(&w.lore_for(&id("torin"), &["Any ore in the DRIFT?"])),
        ["dwarf_drift"]
    );
    assert_eq!(
        ids(&w.lore_for(&id("marta"), &["Any ore in the drift?"])),
        Vec::<&str>::new()
    );
    assert_eq!(
        ids(&w.lore_for(&id("torin"), &["nothing here"])),
        Vec::<&str>::new()
    );
    // Common knowledge reaches everyone who hears it named.
    assert_eq!(
        ids(&w.lore_for(&id("marta"), &["the warden"])),
        ["the_warden"]
    );
    let both = w.lore_for(&id("torin"), &["the warden", "and the seam"]);
    assert_eq!(
        ids(&both),
        ["dwarf_drift", "the_warden"],
        "in the pack's order"
    );
    assert!(both[0].text.contains("dwarf drift"));
}

#[test]
fn a_rumour_travels_only_on_foot() {
    let mut w = world();
    place(&mut w, "pc_kestrel", "smithy");
    place(&mut w, "giant_rat_1", "smithy");
    assert!(!knows(&w, "pc_kestrel", "dwarf_drift"));
    // Said in the smithy: the tavern hears nothing.
    say(&mut w, "torin", "There is still a seam under the ossuary.");
    assert!(
        knows(&w, "pc_kestrel", "dwarf_drift"),
        "heard it in the room"
    );
    assert!(
        !knows(&w, "giant_rat_1", "dwarf_drift"),
        "a mob never learns"
    );
    assert!(
        !knows(&w, "marta", "dwarf_drift"),
        "the tavern heard nothing"
    );
    // Someone who does not know it says the key: nobody learns.
    place(&mut w, "guard_01", "rusty_flagon_taproom");
    say(&mut w, "guard_01", "What drift?");
    assert!(!knows(&w, "marta", "dwarf_drift"));
    // Kestrel walks it to the tavern.
    place(&mut w, "pc_kestrel", "rusty_flagon_taproom");
    say(
        &mut w,
        "pc_kestrel",
        "Torin says the drift still gives ore.",
    );
    assert!(knows(&w, "marta", "dwarf_drift"));
    assert!(knows(&w, "guard_01", "dwarf_drift"));
    assert_eq!(
        ids(&w.lore_for(&id("marta"), &["the drift"])),
        ["dwarf_drift"],
        "and her next wake carries it"
    );
}

#[test]
fn a_line_without_a_key_teaches_nothing() {
    let mut w = world();
    place(&mut w, "pc_kestrel", "smithy");
    say(&mut w, "torin", "Ore. I need ore.");
    assert!(!knows(&w, "pc_kestrel", "dwarf_drift"));
}

#[test]
fn a_secret_that_does_not_spread_stays_kept() {
    let mut w = world();
    assert!(knows(&w, "marta", "vich_debts"));
    say(&mut w, "marta", "Vich came by again.");
    assert!(!knows(&w, "pc_kestrel", "vich_debts"), "spreads = false");
    assert_eq!(ids(&w.lore_for(&id("marta"), &["vich"])), ["vich_debts"]);
}

#[test]
fn a_room_entry_is_known_while_standing_there() {
    let pack = WorldPack::crypt_v01()
        .unwrap()
        .with_lore(
            r#"
[lore.anvil]
keys = ["anvil"]
text = "The anvil was forged in the old country."
rooms = ["smithy"]
"#,
        )
        .unwrap();
    let mut w = World::new(Arc::new(pack), 42);
    assert!(knows(&w, "torin", "anvil"));
    assert!(!knows(&w, "marta", "anvil"));
    place(&mut w, "marta", "smithy");
    assert_eq!(ids(&w.lore_for(&id("marta"), &["that anvil"])), ["anvil"]);
    place(&mut w, "marta", "rusty_flagon_taproom");
    assert!(!knows(&w, "marta", "anvil"), "only while there");
}

#[test]
fn a_wake_carries_at_most_its_budget() {
    let mut toml = String::new();
    for i in 0..6 {
        let _ = writeln!(
            toml,
            "[lore.e{i}]\nkeys = [\"k{i}\"]\ntext = \"{}\"\neveryone = true",
            "x".repeat(300)
        );
    }
    toml.push_str("[lore.f]\nkeys = [\"short\"]\ntext = \"tiny\"\neveryone = true\n");
    let pack = WorldPack::crypt_v01().unwrap().with_lore(&toml).unwrap();
    let w = World::new(Arc::new(pack), 42);
    let all = ["k0 k1 k2 k3 k4 k5 short"];
    let got = w.lore_for(&id("torin"), &all);
    assert_eq!(ids(&got), ["e0", "e1", "e2", "e3"], "four at most");
    let chars: usize = got.iter().map(|l| l.text.chars().count()).sum();
    assert!(chars <= crate::lore::MAX_LORE_CHARS as usize);
    // A long entry that does not fit leaves room for a short one.
    let toml = format!(
        "[lore.a]\nkeys=[\"a\"]\ntext=\"{a}\"\neveryone=true\n[lore.b]\nkeys=[\"b\"]\ntext=\"{a}\"\neveryone=true\n[lore.c]\nkeys=[\"c\"]\ntext=\"{a}\"\neveryone=true\n[lore.d]\nkeys=[\"d\"]\ntext=\"tiny\"\neveryone=true\n",
        a = "y".repeat(500)
    );
    let pack = WorldPack::crypt_v01().unwrap().with_lore(&toml).unwrap();
    let w = World::new(Arc::new(pack), 42);
    assert_eq!(
        ids(&w.lore_for(&id("torin"), &["a b c d"])),
        ["a", "b", "d"]
    );
}

#[test]
fn what_was_learned_survives_a_snapshot_and_no_view_shows_it() {
    let mut w = world();
    place(&mut w, "pc_kestrel", "smithy");
    say(&mut w, "torin", "the seam");
    let snap = w.snapshot();
    let json = serde_json::to_string(&snap).unwrap();
    let back: WorldState = serde_json::from_str(&json).unwrap();
    assert!(back.lore_learned[&LoreId::from("dwarf_drift")].contains(&id("pc_kestrel")));
    let old: WorldState = serde_json::from_str(
        &json.replace(",\"lore_learned\":{\"dwarf_drift\":[\"pc_kestrel\"]}", ""),
    )
    .unwrap();
    assert!(
        old.lore_learned.is_empty(),
        "a save from before the lorebook loads"
    );
    for v in [
        w.look_view(&id("pc_kestrel")),
        w.sheet_view(&id("pc_kestrel")),
    ] {
        let s = v.to_string();
        assert!(!s.contains("lore") && !s.contains("dwarf_drift"), "{s}");
    }
}

#[test]
fn the_shipped_lorebook_loads_and_a_bad_one_is_refused() {
    assert_eq!(WorldPack::crypt_v01().unwrap().lore.len(), 4);
    let err = WorldPack::crypt_v01()
        .unwrap()
        .with_lore("[lore.x]\nkeys = [\"k\"]\ntext = \"t\"\nknown_by = [\"nobody\"]\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown cast"), "{err}");
    let err = WorldPack::crypt_v01()
        .unwrap()
        .with_lore("[lore.x]\nkeyz = []\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("lore.toml"), "{err}");
}
