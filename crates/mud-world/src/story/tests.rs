//! The arc file, its checks and the story kernels.

use proptest::prelude::*;

use super::*;
use crate::WorldPack;

fn pack() -> WorldPack {
    WorldPack::crypt_v01().unwrap()
}

#[test]
fn the_shipped_crypt_arc_loads() {
    let p = pack();
    let arc = &p.arcs[&ArcId::from("the_restless_warden")];
    assert_eq!(arc.beats.len(), 4);
    assert_eq!(arc.beats[0].id, BeatId::from("past_the_vault"));
    assert_eq!(
        arc.beats[0].requires,
        [Require::Entered(RoomId::from("ossuary_crypt"))]
    );
    let total: u64 = arc.beats.iter().map(|b| b.after_minutes).sum();
    assert!(total >= 24 * 60, "the arc spans more than a day");
    assert!(arc.watches_room(&RoomId::from("ossuary_crypt")));
    assert!(arc.watches_slain(&EntityId::from("skeletal_warden")));
    assert!(!arc.watches_slain(&EntityId::from("marta")));
}

fn bad(text: &str) -> Vec<String> {
    match pack().with_arcs(text) {
        Err(crate::pack::PackError::Invalid(p)) => p,
        other => panic!("{other:?}"),
    }
}

const GOOD: &str = r#"
[arc.a]
title = "T"
hook = "H"
plot = "P"
[[arc.a.beats]]
id = "one"
public = "p"
"#;

#[test]
fn a_minimal_arc_loads_and_a_pack_may_have_none() {
    assert_eq!(pack().with_arcs(GOOD).unwrap().arcs.len(), 1);
    assert!(pack().with_arcs("").unwrap().arcs.is_empty(), "no arcs");
}

#[test]
fn every_reference_and_bound_is_checked() {
    let p = bad(r#"
[arc.a]
title = ""
hook = "H"
plot = "P"
[[arc.a.beats]]
id = "one"
after_minutes = 999999
requires = [{ entered = "nowhere" }, { slain = "nobody" }, { holds = "nothing" }, { met = "noone" }, { flag = "" }]
cast.pc_kestrel = "a player"
cast.skeletal_warden = "a mob"
cast.ghost = "unknown"
cast.marta = ""
[[arc.a.beats]]
id = "one"
"#);
    let all = p.join("\n");
    for want in [
        "title needs",
        "waits more than",
        "more than 4 conditions",
        "unknown room nowhere",
        "unknown cast nobody",
        "unknown item nothing",
        "unknown cast noone",
        "unknown an empty flag",
        "cues pc_kestrel, which no mind plays or a player plays",
        "cues skeletal_warden",
        "cues unknown cast ghost",
        "cue for marta needs",
        "has two beats one",
        "does nothing",
    ] {
        assert!(all.contains(want), "{want} missing from:\n{all}");
    }
    assert!(
        bad("[arc.a]\ntitle = \"T\"\nhook = \"H\"\nplot = \"P\"\nbeats = []\n")
            .join("")
            .contains("needs 1 to 12 beats")
    );
    assert!(bad("[arc.A]\ntitle = \"T\"\nhook = \"H\"\nplot = \"P\"\n[[arc.A.beats]]\nid = \"x\"\npublic = \"p\"\n")
        .join("")
        .contains("an id is lower case"));
    assert!(
        pack().with_arcs("[arc.a]\nwho = 1\n").is_err(),
        "unknown keys refused"
    );
}

#[test]
fn a_beat_is_due_only_in_order_after_its_wait_and_when_it_holds() {
    assert!(beat_due(0, 2, 100, 0, 100, true));
    assert!(!beat_due(0, 2, 99, 0, 100, true), "too soon");
    assert!(!beat_due(0, 2, 100, 0, 100, false), "conditions fail");
    assert!(!beat_due(2, 2, 100, 0, 0, true), "the arc ended");
    assert!(
        !beat_due(0, 2, 5, 10, 0, true),
        "a clock behind the last beat"
    );
}

#[test]
fn only_notes_for_cued_members_within_bounds_are_kept() {
    let beat = &pack().arcs[&ArcId::from("the_restless_warden")].beats[0];
    let long = "x".repeat(MAX_NOTE_CHARS + 1);
    let notes = BTreeMap::from([
        (EntityId::from("marta"), "  Ask the courier.  ".to_owned()),
        (EntityId::from("guard_01"), long),
        (EntityId::from("torin"), "not cued".to_owned()),
    ]);
    let kept = kept_notes(beat, &notes);
    assert_eq!(
        kept,
        BTreeMap::from([(EntityId::from("marta"), "Ask the courier.".to_owned())])
    );
    assert!(note_kept(true, MAX_NOTE_CHARS, MAX_NOTE_CHARS));
    assert!(!note_kept(true, 0, MAX_NOTE_CHARS));
    assert!(!note_kept(false, 1, MAX_NOTE_CHARS));
}

proptest! {
    #[test]
    fn due_implies_in_order_and_waited(
        fired in 0usize..20, total in 0usize..20,
        now in 0u64..1_000_000, since in 0u64..1_000_000, wait in 0u64..1_000_000,
        holds: bool,
    ) {
        if beat_due(fired, total, now, since, wait, holds) {
            prop_assert!(fired < total && holds && now >= since + wait);
        }
    }
}
