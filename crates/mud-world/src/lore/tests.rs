use super::*;

fn def(keys: &[&str], text: &str) -> LoreDef {
    LoreDef {
        keys: keys.iter().map(|k| (*k).to_owned()).collect(),
        text: text.to_owned(),
        known_by: Vec::new(),
        everyone: true,
        rooms: Vec::new(),
        spreads: true,
    }
    .normalized()
}

#[test]
fn a_key_matches_whole_words_only_and_without_case() {
    assert!(names_word("the drift is dry", "drift"));
    assert!(names_word("drift.", "drift"));
    assert!(names_word("(drift)", "drift"));
    assert!(!names_word("the drifts are dry", "drift"));
    assert!(!names_word("adrift", "drift"));
    assert!(names_word("the dwarf drift, yes", "dwarf drift"));
    assert!(!names_word("anything", ""));
    assert!(
        names_word("née drift", "drift"),
        "a non-ASCII letter before a space"
    );
    assert!(
        !names_word("édrift", "drift"),
        "a non-ASCII letter touches it"
    );
    let d = def(&["  Dwarf Drift "], "x");
    assert_eq!(d.keys, ["dwarf drift"]);
    assert!(d.named_in(&"The DWARF DRIFT".to_lowercase()));
}

#[test]
fn the_take_kernel_keeps_its_bounds() {
    assert!(lore_take(true, true, 10, 0, 0, 100, 4));
    assert!(!lore_take(false, true, 10, 0, 0, 100, 4), "unknown");
    assert!(!lore_take(true, false, 10, 0, 0, 100, 4), "not named");
    assert!(!lore_take(true, true, 10, 0, 4, 100, 4), "full");
    assert!(!lore_take(true, true, 101, 0, 0, 100, 4), "too long");
    assert!(lore_take(true, true, 10, 90, 0, 100, 4), "fits exactly");
    assert!(!lore_take(true, true, 10, 91, 0, 100, 4), "over by one");
}

#[test]
fn the_learn_kernel_needs_every_condition() {
    assert!(lore_learns(true, true, true, true, false));
    for i in 0..5 {
        let mut a = [true, true, true, true, false];
        a[i] = !a[i];
        assert!(!lore_learns(a[0], a[1], a[2], a[3], a[4]), "{a:?}");
    }
}

#[test]
fn an_entry_is_checked() {
    let id = LoreId::from("x");
    let cast = |e: &EntityId| e.as_str() == "torin";
    let room = |r: &RoomId| r.as_str() == "smithy";
    assert_eq!(
        def(&["drift"], "text").problems(&id, cast, room),
        Vec::<String>::new()
    );
    let mut bad = def(&[], " ");
    bad.everyone = false;
    bad.known_by = vec![EntityId::from("nobody")];
    bad.rooms = vec![RoomId::from("nowhere")];
    let p = bad.problems(&id, cast, room).join("\n");
    for want in ["keys", "text", "unknown cast", "unknown room"] {
        assert!(p.contains(want), "{want}: {p}");
    }
    let mut nobody = def(&["drift"], "text");
    nobody.everyone = false;
    assert!(nobody.problems(&id, cast, room)[0].contains("known by nobody"));
    let long = def(
        &[&"k".repeat(MAX_KEY_CHARS + 1), "--"],
        &"t".repeat(MAX_TEXT_CHARS + 1),
    );
    assert_eq!(long.problems(&id, cast, room).len(), 3, "{long:?}");
    let many: Vec<String> = (0..=MAX_KEYS).map(|i| format!("k{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(def(&many, "t").problems(&id, cast, room).len(), 1);
}

#[test]
fn every_entry_fits_one_wake() {
    assert!(MAX_TEXT_CHARS <= MAX_LORE_CHARS as usize);
    assert_eq!(def(&["k"], "héllo").cost(), 5, "characters, not bytes");
}
