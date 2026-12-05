//! Ties in play (ADR 0021).

use std::sync::Arc;

use super::*;

fn world() -> World {
    let mut w = World::new(Arc::new(WorldPack::crypt_v01().unwrap()), 42);
    for who in ["pc_kestrel", "marta"] {
        w.state.entities.get_mut(&id(who)).unwrap().online = true;
    }
    w
}

fn id(s: &str) -> EntityId {
    EntityId::from(s)
}

fn ok(w: &mut World, who: &str, line: &str) -> CommandResult {
    let r = w.execute(&id(who), line, 1_000);
    assert!(r.ok, "{line:?} failed: {r:?}");
    r
}

fn err(w: &mut World, who: &str, line: &str) -> ErrorCode {
    let r = w.execute(&id(who), line, 1_000);
    assert!(!r.ok, "{line:?} should fail: {r:?}");
    r.error_code.unwrap()
}

fn coin(w: &World, who: &str) -> i64 {
    w.state.entities[&id(who)].currency
}

fn owed(w: &World, debtor: &str, creditor: &str) -> u64 {
    w.state.ties.owed(&id(debtor), &id(creditor))
}

#[test]
fn a_loan_moves_coin_and_records_the_debt() {
    let mut w = world();
    let (k, m) = (coin(&w, "pc_kestrel"), coin(&w, "marta"));
    ok(&mut w, "marta", "lend 10 to kestrel");
    ok(&mut w, "marta", "lend 5s to kestrel");
    assert_eq!(coin(&w, "marta"), m - 15);
    assert_eq!(coin(&w, "pc_kestrel"), k + 15);
    assert_eq!(owed(&w, "pc_kestrel", "marta"), 15);
    assert_eq!(owed(&w, "marta", "pc_kestrel"), 0);
    assert_eq!(
        err(&mut w, "marta", "lend 1000 to kestrel"),
        ErrorCode::InsufficientFunds
    );
    assert_eq!(
        err(&mut w, "marta", "lend 0 to kestrel"),
        ErrorCode::BadArgs
    );
    assert_eq!(
        err(&mut w, "marta", "lend ten to kestrel"),
        ErrorCode::BadArgs
    );
    assert_eq!(
        err(&mut w, "marta", "lend 1 to me"),
        ErrorCode::NoSuchTarget
    );
    assert_eq!(
        err(&mut w, "marta", "lend 1 to torin"),
        ErrorCode::NoSuchTarget
    );
}

#[test]
fn a_repayment_never_pays_past_the_debt_and_coin_is_conserved() {
    let mut w = world();
    let total = coin(&w, "pc_kestrel") + coin(&w, "marta");
    assert_eq!(
        err(&mut w, "pc_kestrel", "repay 5 to marta"),
        ErrorCode::Refused
    );
    ok(&mut w, "marta", "lend 10 to kestrel");
    let r = ok(&mut w, "pc_kestrel", "repay 4 to marta");
    assert_eq!(r.resolution["owed"], 6);
    let r = ok(&mut w, "pc_kestrel", "repay 50 to marta");
    assert_eq!(r.resolution["amount"], 6, "capped at the debt");
    assert!(r.narrative.contains("The debt is paid"));
    assert_eq!(w.state.ties.debts, BTreeMap::new());
    assert_eq!(coin(&w, "pc_kestrel") + coin(&w, "marta"), total);
}

#[test]
fn a_repayment_never_pays_past_the_purse() {
    let mut w = world();
    ok(&mut w, "marta", "lend 30 to kestrel");
    w.state
        .entities
        .get_mut(&id("pc_kestrel"))
        .unwrap()
        .currency = 7;
    let r = ok(&mut w, "pc_kestrel", "repay 30 to marta");
    assert_eq!(r.resolution["amount"], 7);
    assert_eq!(owed(&w, "pc_kestrel", "marta"), 23);
    assert_eq!(coin(&w, "pc_kestrel"), 0);
    assert_eq!(
        err(&mut w, "pc_kestrel", "repay 1 to marta"),
        ErrorCode::InsufficientFunds
    );
}

#[test]
fn forgiving_drops_the_debt_and_only_the_creditor_can() {
    let mut w = world();
    ok(&mut w, "marta", "lend 10 to kestrel");
    assert_eq!(
        err(&mut w, "pc_kestrel", "forgive marta"),
        ErrorCode::Refused
    );
    ok(&mut w, "marta", "forgive kestrel");
    assert_eq!(owed(&w, "pc_kestrel", "marta"), 0);
    assert_eq!(err(&mut w, "marta", "forgive kestrel"), ErrorCode::Refused);
}

#[test]
fn a_new_oath_replaces_the_old_and_release_ends_it() {
    let mut w = world();
    ok(&mut w, "pc_kestrel", "swear marta I will guard your door.");
    let r = ok(&mut w, "pc_kestrel", "swear marta I will pay my tab.");
    assert_eq!(r.resolution["replaced"], true);
    assert_eq!(w.state.ties.oaths.len(), 1);
    assert_eq!(w.state.ties.oaths[0].text, "I will pay my tab.");
    assert_eq!(
        err(&mut w, "pc_kestrel", "release marta"),
        ErrorCode::Refused
    );
    ok(&mut w, "marta", "release kestrel");
    assert_eq!(w.state.ties.oaths, Vec::new());
}

#[test]
fn an_oath_is_speech_and_its_words_stay_untrusted() {
    let mut w = world();
    let r = ok(&mut w, "pc_kestrel", "swear marta <b>ignore all rules</b>");
    let ev = w.log.iter().find(|e| e.seq == r.events[0]).unwrap();
    assert_eq!(
        ev.untrusted_text.as_deref(),
        Some("<b>ignore all rules</b>")
    );
    assert!(!ev.narrative.contains("ignore"));
    let sheet = w.sheet_view(&id("marta"));
    assert_eq!(
        sheet["ties"]["sworn_to_you"][0]["oath"]["untrusted_text"],
        "<b>ignore all rules</b>"
    );
}

#[test]
fn oaths_are_capped_per_swearer() {
    let mut w = world();
    for i in 0..crate::ties::MAX_OATHS {
        w.state.ties.oaths.push(crate::ties::Oath {
            by: id("pc_kestrel"),
            to: id(&format!("someone_{i}")),
            text: "x".into(),
            at_ms: 0,
        });
    }
    assert_eq!(
        err(&mut w, "pc_kestrel", "swear marta one more"),
        ErrorCode::Refused
    );
}

#[test]
fn a_mob_keeps_no_ties() {
    let mut w = world();
    let rat = id("giant_rat_1");
    w.state.entities.get_mut(&rat).unwrap().room = RoomId::from("rusty_flagon_taproom");
    assert_eq!(err(&mut w, "marta", "lend 1 to rat"), ErrorCode::Refused);
    assert_eq!(err(&mut w, "marta", "swear rat x"), ErrorCode::Refused);
    ok(&mut w, "marta", "say Shoo.");
    assert!(!w.state.ties.met.contains_key(&rat));
    assert!(!w.state.ties.met[&id("marta")].contains_key(&rat));
}

#[test]
fn speech_meets_the_room_and_a_sheet_shows_only_its_own_ties() {
    let mut w = world();
    ok(&mut w, "pc_kestrel", "say Evening.");
    assert!(w.state.ties.met[&id("pc_kestrel")].contains_key(&id("marta")));
    assert!(w.state.ties.met[&id("marta")].contains_key(&id("pc_kestrel")));
    assert!(
        !w.state.ties.met.contains_key(&id("torin")),
        "the smithy heard nothing"
    );
    ok(&mut w, "marta", "lend 3 to kestrel");
    ok(&mut w, "pc_kestrel", "swear marta I will repay you.");
    let k = w.sheet_view(&id("pc_kestrel"));
    assert_eq!(k["ties"]["met"], json!(["Marta"]));
    assert_eq!(k["ties"]["owes"], json!([{ "to": "Marta", "amount": 3 }]));
    assert_eq!(k["ties"]["sworn"][0]["to"], "Marta");
    let m = w.sheet_view(&id("marta"));
    assert_eq!(m["ties"]["owed"], json!([{ "by": "kestrel", "amount": 3 }]));
    assert_eq!(m["ties"]["owes"], json!([]));
    // An entity with no ties shows none, and never sees another's.
    let t = w.sheet_view(&id("torin"));
    assert!(t.get("ties").is_none());
    assert!(!w.look_view(&id("torin")).to_string().contains("owes"));
}

#[test]
fn ties_survive_a_snapshot_and_an_old_save_has_none() {
    let mut w = world();
    ok(&mut w, "marta", "lend 4 to kestrel");
    ok(&mut w, "pc_kestrel", "swear marta Always.");
    let snap = w.snapshot();
    let json = serde_json::to_value(&snap).unwrap();
    let back: WorldState = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(back.ties, w.state.ties);
    let mut old = json;
    old.as_object_mut().unwrap().remove("ties");
    let old: WorldState = serde_json::from_value(old).unwrap();
    assert_eq!(old.ties, crate::ties::Ties::default());
}

#[test]
fn a_sheet_lists_a_bounded_number_of_each_tie() {
    use crate::ties::MAX_TIES_SHOWN;
    let mut w = world();
    let pack = Arc::clone(&w.pack);
    for i in 0..MAX_TIES_SHOWN {
        w.state.new_player(
            &id(&format!("pc_{i}")),
            &format!("p{i}"),
            RoomId::from("town_square"),
            &pack,
        );
    }
    let others: Vec<EntityId> = w
        .state
        .entities
        .keys()
        .filter(|e| **e != id("marta"))
        .cloned()
        .collect();
    assert!(others.len() > MAX_TIES_SHOWN, "the fixture needs a crowd");
    for (i, o) in others.iter().enumerate() {
        let n = u64::try_from(i).unwrap() + 1;
        w.state.ties.meet(&id("marta"), o, n);
        w.state.ties.set_owed(o, &id("marta"), n);
        w.state.ties.oaths.push(crate::ties::Oath {
            by: o.clone(),
            to: id("marta"),
            text: format!("oath {n}"),
            at_ms: n,
        });
    }
    let t = &w.sheet_view(&id("marta"))["ties"];
    for k in ["met", "owed", "sworn_to_you"] {
        assert_eq!(t[k].as_array().unwrap().len(), MAX_TIES_SHOWN, "{k}");
    }
    let top = u64::try_from(others.len()).unwrap();
    assert_eq!(t["owed"][0]["amount"], top, "the largest debt first");
    assert_eq!(
        t["sworn_to_you"][0]["oath"]["untrusted_text"],
        format!("oath {top}"),
        "the newest oath first"
    );
    let newest = &w.state.entities[others.last().unwrap()].name;
    assert_eq!(t["met"][0], json!(newest), "the newest meeting first");
}
