use super::*;

fn id(s: &str) -> EntityId {
    EntityId::from(s)
}

#[test]
fn a_loan_adds_and_saturates() {
    assert_eq!(debt_after_lend(0, 10), 10);
    assert_eq!(debt_after_lend(5, 10), 15);
    assert_eq!(debt_after_lend(u64::MAX - 1, 10), u64::MAX);
    assert_eq!(debt_after_lend(u64::MAX, u64::MAX), u64::MAX);
}

#[test]
fn a_repayment_pays_the_least_of_offer_debt_and_purse() {
    assert_eq!(repay_amount(10, 4, 100), 4);
    assert_eq!(repay_amount(10, 40, 100), 10, "never past the debt");
    assert_eq!(repay_amount(10, 8, 3), 3, "never past the purse");
    assert_eq!(repay_amount(0, 8, 3), 0);
}

#[test]
fn meeting_is_both_ways_and_never_with_oneself() {
    let mut t = Ties::default();
    t.meet(&id("a"), &id("b"), 5);
    assert_eq!(t.met[&id("a")][&id("b")], 5);
    assert_eq!(t.met[&id("b")][&id("a")], 5);
    t.meet(&id("a"), &id("b"), 9);
    assert_eq!(t.met[&id("b")][&id("a")], 9, "the latest meeting wins");
    t.meet(&id("c"), &id("c"), 1);
    assert!(!t.met.contains_key(&id("c")));
}

#[test]
fn a_zero_debt_leaves_no_row() {
    let mut t = Ties::default();
    t.set_owed(&id("a"), &id("b"), 7);
    assert_eq!(t.owed(&id("a"), &id("b")), 7);
    assert_eq!(t.owed(&id("b"), &id("a")), 0);
    t.set_owed(&id("a"), &id("b"), 0);
    assert_eq!(t.debts, BTreeMap::new());
    t.set_owed(&id("x"), &id("y"), 0);
    assert_eq!(t.debts, BTreeMap::new());
}

#[test]
fn an_old_save_without_ties_reads_as_none() {
    let t: Ties = serde_json::from_str("{}").unwrap();
    assert_eq!(t, Ties::default());
}
