//! The scene director against a real world (ADR 0022).

use std::collections::HashMap;
use std::sync::Arc;

use mud_world::{EntityId, RoomId, World, WorldPack};

use super::*;
use crate::scene::SceneConfig;

const TAPROOM: &str = "rusty_flagon_taproom";

fn id(s: &str) -> EntityId {
    EntityId::from(s)
}

fn taproom() -> RoomId {
    RoomId::from(TAPROOM)
}

/// The Rusty Flagon with Marta, Vich and Torin in the taproom, and Ada,
/// a human, walked in from the square.
fn flagon() -> (World, EntityId) {
    let w = World::new(Arc::new(WorldPack::crypt_v01().unwrap()), 3);
    let mut st = w.snapshot();
    for who in ["marta", "vich", "torin"] {
        let e = st.entities.get_mut(&id(who)).unwrap();
        e.room = taproom();
        e.online = true;
    }
    let mut w = World::from_state(Arc::new(WorldPack::crypt_v01().unwrap()), st, Vec::new());
    let ada = w.login("ada", 0).unwrap();
    assert!(w.execute(&ada, "e", 0).ok);
    w.drain_fresh();
    (w, ada)
}

fn router(max_turns: u32) -> Router {
    Router::new(RouterConfig {
        scene: SceneConfig {
            max_turns,
            ..SceneConfig::default()
        },
        ..RouterConfig::default()
    })
}

fn act(w: &mut World, r: &mut Router, who: &EntityId, line: &str, now: u64) -> Vec<RouteNote> {
    let res = w.execute(who, line, now);
    assert!(res.ok, "{line}: {res:?}");
    let rt = HashMap::new();
    w.drain_fresh()
        .iter()
        .flat_map(|e| r.observe(e, w, &rt, now))
        .collect()
}

fn queued(notes: &[RouteNote]) -> Vec<String> {
    notes
        .iter()
        .filter_map(|n| match n {
            RouteNote::Queued { entity, .. } => Some(entity.to_string()),
            _ => None,
        })
        .collect()
}

/// Runs the scene: each step gives a turn, takes the one due wake, has
/// its member speak, and ends the wake. Returns who spoke, in order.
fn play(w: &mut World, r: &mut Router, mut now: u64, steps: usize) -> (Vec<String>, u64) {
    let mut spoke = Vec::new();
    for _ in 0..steps {
        let given = queued(&r.direct_scenes(w, now));
        now += 2_000;
        let wakes = r.due(now);
        assert!(wakes.len() <= 1, "one turn at a time: {wakes:?}");
        assert_eq!(
            given,
            wakes
                .iter()
                .map(|k| k.entity.to_string())
                .collect::<Vec<_>>(),
            "only the member given the turn wakes"
        );
        let Some(wake) = wakes.into_iter().next() else {
            break;
        };
        assert_eq!(wake.reason, SCENE_TURN);
        let me = wake.entity.clone();
        let notes = act(w, r, &me, "say Aye.", now);
        assert_eq!(
            queued(&notes),
            Vec::<String>::new(),
            "no one else wakes on a member's line: {notes:?}"
        );
        r.finish_seen(&me, now, w.last_seq());
        spoke.push(me.to_string());
        now += 1_000;
    }
    (spoke, now)
}

#[test]
fn a_three_character_scene_runs_to_its_cap_with_no_one_out_of_turn() {
    let (mut w, ada) = flagon();
    let mut r = router(6);
    let notes = act(&mut w, &mut r, &ada, "say Evening, all.", 1_000);
    for m in ["marta", "vich", "torin"] {
        assert!(
            notes
                .iter()
                .any(|n| matches!(n, RouteNote::Held { entity, .. } if entity.as_str() == m)),
            "{m} waits for its turn: {notes:?}"
        );
    }
    let scene = r.scene(&taproom()).unwrap();
    assert_eq!(scene.cast.len(), 3);
    let order: Vec<String> = scene.cast.iter().map(ToString::to_string).collect();
    let (spoke, now) = play(&mut w, &mut r, 1_000, 20);
    assert_eq!(spoke.len(), 6, "the scene runs to its cap: {spoke:?}");
    let expect: Vec<String> = (0..6).map(|i| order[i % 3].clone()).collect();
    assert_eq!(spoke, expect, "the turn goes round in cast order");
    assert_eq!(r.scene(&taproom()).unwrap().turns, 6);
    // Spent: a member's line wakes no one, however long the room waits.
    let notes = act(&mut w, &mut r, &id("marta"), "say Vich, Torin?", now);
    assert_eq!(queued(&notes), Vec::<String>::new(), "{notes:?}");
    assert_eq!(
        queued(&r.direct_scenes(&w, now + 60_000)),
        Vec::<String>::new()
    );
    assert_eq!(r.due(now + 600_000), Vec::new());
    // Ada speaks again: a fresh scene.
    act(&mut w, &mut r, &ada, "say Another round.", now + 700_000);
    assert_eq!(r.scene(&taproom()).unwrap().turns, 0);
    assert_eq!(queued(&r.direct_scenes(&w, now + 700_000)).len(), 1);
}

#[test]
fn a_named_member_speaks_first() {
    let (mut w, ada) = flagon();
    let mut r = router(6);
    act(&mut w, &mut r, &ada, "say Torin, any work?", 1_000);
    assert_eq!(queued(&r.direct_scenes(&w, 1_000)), ["torin"]);
    r.due(5_000);
    act(&mut w, &mut r, &id("torin"), "say Ask Vich.", 5_000);
    r.finish_seen(&id("torin"), 5_000, w.last_seq());
    assert_eq!(queued(&r.direct_scenes(&w, 6_000)), ["vich"]);
}

#[test]
fn an_interrupt_still_wakes_a_member_at_once() {
    let (mut w, ada) = flagon();
    let mut r = router(6);
    act(&mut w, &mut r, &ada, "say Evening.", 1_000);
    let notes = act(&mut w, &mut r, &ada, "tell marta I need a room", 1_100);
    assert_eq!(queued(&notes), ["marta"]);
}

#[test]
fn a_scene_closes_when_no_player_is_left_and_the_chatter_bound_holds() {
    let (mut w, ada) = flagon();
    let mut r = router(64);
    act(&mut w, &mut r, &ada, "say Goodnight.", 1_000);
    act(&mut w, &mut r, &ada, "w", 1_100);
    assert_eq!(queued(&r.direct_scenes(&w, 1_200)), Vec::<String>::new());
    assert!(r.scene(&taproom()).is_none(), "no player: the scene closes");
    // The agents alone: the anti-chatter counter governs the room again.
    let mut woken = 0;
    for (i, (who, to)) in [("marta", "vich"), ("vich", "marta"), ("marta", "vich")]
        .iter()
        .enumerate()
    {
        let notes = act(
            &mut w,
            &mut r,
            &id(who),
            &format!("say {to}, one more."),
            2_000 + u64::try_from(i).unwrap(),
        );
        woken += queued(&notes).len();
    }
    assert!(
        woken <= usize::from(MAX_AGENT_ONLY_TURNS) * 2,
        "{woken} wakes"
    );
    assert_eq!(r.agent_only_turns(&taproom()), 3);
}

#[test]
fn the_budget_ends_a_scene_and_a_stale_turn_passes_on() {
    let (mut w, ada) = flagon();
    let mut r = Router::new(RouterConfig {
        scene: SceneConfig {
            token_budget: 500,
            turn_timeout_ms: 10_000,
            ..SceneConfig::default()
        },
        ..RouterConfig::default()
    });
    act(&mut w, &mut r, &ada, "say Evening.", 1_000);
    let first = queued(&r.direct_scenes(&w, 1_000));
    assert_eq!(first.len(), 1);
    // The turn's wake never starts: after the timeout the turn passes on.
    assert_eq!(
        queued(&r.direct_scenes(&w, 5_000)),
        Vec::<String>::new(),
        "still out"
    );
    let next = queued(&r.direct_scenes(&w, 11_000));
    assert_eq!(next.len(), 1);
    assert_ne!(next, first);
    let k = id(&next[0]);
    r.pending.remove(&id(&first[0]));
    assert_eq!(r.due(20_000).len(), 1);
    r.scene_spend(&k, 600);
    r.finish(&k, 20_000);
    act(&mut w, &mut r, &id("marta"), "say More?", 21_000);
    assert_eq!(
        queued(&r.direct_scenes(&w, 21_000)),
        Vec::<String>::new(),
        "the budget is spent"
    );
}

#[test]
fn a_member_who_left_is_passed_over() {
    let (mut w, ada) = flagon();
    let mut r = router(6);
    act(&mut w, &mut r, &ada, "say Evening.", 1_000);
    let order: Vec<EntityId> = r.scene(&taproom()).unwrap().cast.clone();
    // The first in order steps out: the turn goes to the next.
    let gone = &order[0];
    let _ = w.execute(gone, "w", 1_100);
    w.drain_fresh();
    assert_eq!(queued(&r.direct_scenes(&w, 1_200)), [order[1].to_string()]);
}

#[test]
fn one_agent_alone_with_a_player_opens_no_scene() {
    let mut w = World::new(Arc::new(WorldPack::crypt_v01().unwrap()), 3);
    let mut r = router(6);
    let ada = w.login("ada", 0).unwrap();
    w.drain_fresh();
    act(&mut w, &mut r, &ada, "e", 0);
    let notes = act(&mut w, &mut r, &ada, "say Evening.", 1_000);
    assert!(r.scene(&taproom()).is_none());
    assert_eq!(queued(&notes), ["marta"]);
}
