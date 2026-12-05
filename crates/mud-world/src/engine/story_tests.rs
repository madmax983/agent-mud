//! Story arcs in the engine (ADR 0025): the step, the witness hook, firing
//! and the views.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::ids::{ArcId, BeatId};
use crate::story::StoryError;

const HOUR: u64 = 3_600_000;

fn world() -> World {
    World::new(Arc::new(WorldPack::crypt_v01().unwrap()), 1)
}

fn id(s: &str) -> EntityId {
    EntityId::from(s)
}

fn arc() -> ArcId {
    ArcId::from("the_restless_warden")
}

fn beat(s: &str) -> BeatId {
    BeatId::from(s)
}

fn no_notes() -> BTreeMap<EntityId, String> {
    BTreeMap::new()
}

/// A player who walked to the ossuary: the alley and the cellar, past the
/// locked grate, are moved through directly.
fn into_ossuary(w: &mut World, now: u64) -> EntityId {
    let ada = w.login("ada", now).unwrap();
    let vault = RoomId::from("wine_vault");
    for e in w.state.entities.values_mut() {
        if e.hostile && e.room == vault {
            e.room = RoomId::from("rat_warren");
        }
    }
    w.state.entities.get_mut(&ada).unwrap().room = vault;
    let r = w.execute(&ada, "s", now);
    assert!(r.ok, "{r:?}");
    assert_eq!(w.state.entities[&ada].room, RoomId::from("ossuary_crypt"));
    ada
}

#[test]
fn the_step_starts_each_arc_once_and_nothing_is_due_before_a_player_acts() {
    let mut w = world();
    assert!(w.story_step(1_000).is_empty(), "nothing due at the start");
    assert_eq!(w.state.story[&arc()].started_ms, 1_000);
    w.story_step(9_000);
    assert_eq!(w.state.story[&arc()].started_ms, 1_000, "started once");
    assert!(w.story_step(100 * HOUR).is_empty(), "nobody went below");
}

#[test]
fn a_player_entering_the_ossuary_makes_the_first_beat_due() {
    let mut w = world();
    w.story_step(0);
    into_ossuary(&mut w, 10);
    assert!(
        w.state.story[&arc()]
            .entered
            .contains(&RoomId::from("ossuary_crypt"))
    );
    let due = w.story_step(20);
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].beat, beat("past_the_vault"));
}

#[test]
fn an_npc_walking_in_is_no_player_act_and_an_unstarted_arc_records_nothing() {
    let mut w = world();
    let vault = RoomId::from("wine_vault");
    for e in w.state.entities.values_mut() {
        if e.hostile && e.room == vault {
            e.room = RoomId::from("rat_warren");
        }
    }
    w.state.entities.get_mut(&id("marta")).unwrap().room = vault;
    w.story_step(0);
    w.execute(&id("marta"), "s", 1);
    assert!(
        w.state.story[&arc()].entered.is_empty(),
        "an NPC is no player"
    );
    let mut fresh = world();
    into_ossuary(&mut fresh, 1);
    assert!(fresh.state.story.is_empty(), "the step starts an arc");
}

#[test]
fn a_beat_fires_once_in_order_with_kept_notes_and_cues_the_sheets() {
    let mut w = world();
    w.story_step(0);
    into_ossuary(&mut w, 10);
    assert_eq!(
        w.fire_beat(20, &arc(), &beat("the_warden_falls"), &no_notes()),
        Err(StoryError::NotNext(beat("the_warden_falls")))
    );
    let notes = BTreeMap::from([
        (id("marta"), "The courier Ada came back pale.".to_owned()),
        (id("torin"), "not cued".to_owned()),
    ]);
    let cued = w
        .fire_beat(20, &arc(), &beat("past_the_vault"), &notes)
        .unwrap();
    assert_eq!(cued, [id("guard_01"), id("marta")]);
    assert_eq!(
        w.fire_beat(21, &arc(), &beat("past_the_vault"), &no_notes()),
        Err(StoryError::NotNext(beat("past_the_vault"))),
        "never twice"
    );
    let fired = &w.state.story[&arc()].fired[0];
    assert_eq!(fired.notes.len(), 1, "torin is not cued");

    let marta = w.sheet_view(&id("marta"));
    assert_eq!(marta["story"][0]["arc"], "The restless warden");
    assert!(
        marta["story"][0]["cue"]
            .as_str()
            .unwrap()
            .contains("into the ossuary")
    );
    assert_eq!(
        marta["story"][0]["dm_note"],
        json!({ "untrusted_text": "The courier Ada came back pale." })
    );
    let hale = w.sheet_view(&id("guard_01"));
    assert!(hale["story"][0].get("dm_note").is_none());
    assert!(w.sheet_view(&id("torin")).get("story").is_none());
    let ada = w
        .state
        .entities
        .values()
        .find(|e| e.human)
        .unwrap()
        .id
        .clone();
    assert!(
        w.sheet_view(&ada).get("story").is_none(),
        "players get no cue"
    );
}

#[test]
fn a_beat_waits_for_its_time_and_its_conditions() {
    let mut w = world();
    w.story_step(0);
    let ada = into_ossuary(&mut w, 10);
    w.fire_beat(20, &arc(), &beat("past_the_vault"), &no_notes())
        .unwrap();
    // The charm is in the ossuary: Ada takes it.
    let r = w.execute(&ada, "get charm", 30);
    assert!(r.ok, "{r:?}");
    assert!(
        w.story_step(20 + 5 * HOUR).is_empty(),
        "six hours not passed"
    );
    assert_eq!(
        w.fire_beat(
            20 + 5 * HOUR,
            &arc(),
            &beat("the_charm_comes_up"),
            &no_notes()
        ),
        Err(StoryError::NotDue(beat("the_charm_comes_up")))
    );
    let due = w.story_step(20 + 6 * HOUR);
    assert_eq!(due[0].beat, beat("the_charm_comes_up"));
    assert_eq!(due[0].due_since_ms, 20 + 6 * HOUR);
    // Dropping the charm makes it not hold again.
    w.execute(&ada, "drop charm", 40);
    assert!(
        w.story_step(20 + 7 * HOUR).is_empty(),
        "the charm was dropped"
    );
}

#[test]
fn a_player_slaying_the_warden_is_recorded_and_a_mob_kill_is_not() {
    let mut w = world();
    w.story_step(0);
    let ada = w.login("ada", 1).unwrap();
    let warden = id("skeletal_warden");
    let mut ctx = Ctx {
        now: 2,
        ..Ctx::default()
    };
    let spec = Emit::new(EventKind::Death, None, "The warden dies.")
        .actor(&warden, crate::event::VERB_DIE)
        .target(&id("giant_rat_1"));
    w.emit(&mut ctx, spec);
    assert!(w.state.story[&arc()].slain.is_empty(), "a rat is no player");
    let spec = Emit::new(EventKind::Death, None, "The warden dies.")
        .actor(&warden, crate::event::VERB_DIE)
        .target(&ada);
    w.emit(&mut ctx, spec);
    assert!(w.state.story[&arc()].slain.contains(&warden));
}

#[test]
fn players_see_the_hook_and_public_lines_and_the_dm_sees_the_plot() {
    let mut w = world();
    w.story_step(0);
    let before = w.player_story();
    assert_eq!(before.len(), 1);
    assert!(before[0].hook.contains("Hale"));
    assert!(before[0].so_far.is_empty() && !before[0].ended);
    into_ossuary(&mut w, 10);
    let dm = w.story_dm_view(&arc());
    assert!(dm["plot"].as_str().unwrap().contains("dwarf foreman"));
    assert_eq!(dm["next"]["beat"], "past_the_vault");
    assert_eq!(dm["next"]["cues"][1]["name"], "Marta");
    w.fire_beat(20, &arc(), &beat("past_the_vault"), &no_notes())
        .unwrap();
    let after = w.player_story();
    assert_eq!(after[0].so_far.len(), 1);
    let shown = serde_json::to_string(&after).unwrap();
    assert!(!shown.contains("dwarf foreman"), "never the plot");
    assert!(!shown.contains("Sell nothing"), "never a cue");
    assert_eq!(w.story_status()[0]["fired"], 1);
    assert_eq!(w.story_status()[0]["next"], "the_charm_comes_up");
    assert!(w.story_dm_view(&ArcId::from("nope")).is_null());
}

#[test]
fn arc_progress_survives_a_save_and_an_old_save_has_none() {
    let mut w = world();
    w.story_step(5);
    let saved = serde_json::to_value(&w.state).unwrap();
    let back: WorldState = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(back.story[&arc()].started_ms, 5);
    let mut old = saved;
    old.as_object_mut().unwrap().remove("story");
    let back: WorldState = serde_json::from_value(old).unwrap();
    assert!(back.story.is_empty(), "an old save has no arcs");
}

/// The P6 exit: the crypt arc runs over two real days, and each beat lands
/// on the characters it cues because of what a player did.
#[test]
fn the_crypt_arc_runs_over_two_days_on_what_players_did() {
    let mut w = world();
    let day0 = 1_800_000_000_000;
    w.story_step(day0);
    // Day 1, evening: Ada goes below, into the ossuary.
    let ada = into_ossuary(&mut w, day0 + 18 * HOUR);
    let due = w.story_step(day0 + 18 * HOUR);
    assert_eq!(due[0].beat, beat("past_the_vault"));
    w.fire_beat(
        day0 + 18 * HOUR,
        &arc(),
        &beat("past_the_vault"),
        &no_notes(),
    )
    .unwrap();
    assert!(
        w.sheet_view(&id("marta"))["story"][0]["cue"]
            .as_str()
            .unwrap()
            .contains("ossuary")
    );
    // She takes the bone charm, and six hours on Vich hears of it.
    assert!(w.execute(&ada, "get charm", day0 + 18 * HOUR + 1).ok);
    let t = day0 + 24 * HOUR;
    assert_eq!(w.story_step(t)[0].beat, beat("the_charm_comes_up"));
    w.fire_beat(t, &arc(), &beat("the_charm_comes_up"), &no_notes())
        .unwrap();
    assert!(
        w.sheet_view(&id("vich"))["story"][0]["cue"]
            .as_str()
            .unwrap()
            .contains("bone charm")
    );
    assert!(
        w.sheet_view(&id("guard_01")).get("story").is_none(),
        "Hale's cue ended with the beat before"
    );
    // Day 2: she slays the warden; twelve hours after the charm beat, the
    // watch hears.
    let mut ctx = Ctx {
        now: day0 + 30 * HOUR,
        ..Ctx::default()
    };
    let spec = Emit::new(EventKind::Death, None, "The warden dies.")
        .actor(&id("skeletal_warden"), crate::event::VERB_DIE)
        .target(&ada);
    w.emit(&mut ctx, spec);
    assert!(
        w.story_step(day0 + 35 * HOUR).is_empty(),
        "twelve hours not passed"
    );
    let t = day0 + 36 * HOUR;
    assert_eq!(w.story_step(t)[0].beat, beat("the_warden_falls"));
    w.fire_beat(t, &arc(), &beat("the_warden_falls"), &no_notes())
        .unwrap();
    assert!(
        w.sheet_view(&id("torin"))["story"][0]["cue"]
            .as_str()
            .unwrap()
            .contains("pick")
    );
    // Day 3: a day after the warden fell, it walks again, and the arc ends.
    let t = day0 + 60 * HOUR;
    assert_eq!(w.story_step(t)[0].beat, beat("it_walks_again"));
    w.fire_beat(t, &arc(), &beat("it_walks_again"), &no_notes())
        .unwrap();
    assert!(w.story_step(t + 100 * HOUR).is_empty(), "the arc ended");
    let story = w.player_story();
    assert!(story[0].ended);
    assert_eq!(story[0].so_far.len(), 4);
    assert!(t - day0 >= 48 * HOUR, "over two real days");
}
