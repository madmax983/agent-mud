//! Ties in code (ADR 0021): debts between characters.
//!
//! Mirrors `crates/mud-world/src/ties.rs`. The text between the mirror
//! markers must match the Rust source; only the spec clauses differ.
//!
//! - `debt_after_lend` adds a loan to a debt, saturating at `u64::MAX`.
//! - `repay_amount` is what a repayment pays: the offer, but never more
//!   than the debt or the payer's purse.
//! - The ledger model folds lends, repayments and a forgive over one debt.
//!   While the loans stay below `u64::MAX` in total, the debt is always
//!   what was lent less what was paid and forgiven
//!   (`lemma_the_debt_is_lent_less_paid`), so a repayment never pays back
//!   more than was lent (`lemma_never_repaid_beyond_the_loans`), and no
//!   repayment ever takes more than the purse held
//!   (`lemma_a_repayment_fits_the_purse`).

use vstd::prelude::*;

verus! {

// mirror-begin ties_consts
/// The most oaths one entity has sworn at once.
pub const MAX_OATHS: usize = 8;
/// The most entries a sheet lists for each kind of tie.
pub const MAX_TIES_SHOWN: usize = 12;
// mirror-end ties_consts

// mirror-begin debt_after_lend
/// What a debtor owes after a loan of `amount` more, saturating.
#[must_use]
pub const fn debt_after_lend(owed: u64, amount: u64) -> (r: u64)
    ensures
        owed as int + amount as int <= u64::MAX ==> r == owed + amount,
        r >= owed,
{
    if amount > u64::MAX - owed {
        u64::MAX
    } else {
        owed + amount
    }
}
// mirror-end debt_after_lend

pub open spec fn min3(a: u64, b: u64, c: u64) -> u64 {
    if a <= b && a <= c {
        a
    } else if b <= c {
        b
    } else {
        c
    }
}

// mirror-begin repay_amount
/// What a repayment pays: the `offered` amount, but never more than is
/// `owed`, nor more than the payer's `purse`.
#[must_use]
pub const fn repay_amount(owed: u64, offered: u64, purse: u64) -> (r: u64)
    ensures
        r == min3(owed, offered, purse),
        r <= owed && r <= offered && r <= purse,
{
    let mut r = offered;
    if owed < r {
        r = owed;
    }
    if purse < r {
        r = purse;
    }
    r
}
// mirror-end repay_amount

/// One step of a debt's life.
pub enum DebtStep {
    Lend(u64),
    Repay(u64, u64),
    Forgive,
}

/// The debt, and what was lent, paid and forgiven, after `steps`.
pub struct Ledger {
    pub owed: u64,
    pub lent: int,
    pub paid: int,
    pub forgiven: int,
}

pub open spec fn ledger(steps: Seq<DebtStep>) -> Ledger
    decreases steps.len(),
{
    if steps.len() == 0 {
        Ledger { owed: 0, lent: 0, paid: 0, forgiven: 0 }
    } else {
        let l = ledger(steps.drop_last());
        match steps.last() {
            DebtStep::Lend(n) => Ledger {
                owed: if n > u64::MAX - l.owed { u64::MAX } else { (l.owed + n) as u64 },
                lent: l.lent + n,
                ..l
            },
            DebtStep::Repay(offered, purse) => {
                let p = min3(l.owed, offered, purse);
                Ledger { owed: (l.owed - p) as u64, paid: l.paid + p, ..l }
            },
            DebtStep::Forgive => Ledger { owed: 0, forgiven: l.forgiven + l.owed, ..l },
        }
    }
}

/// The total of the loans in `steps`.
pub open spec fn loans(steps: Seq<DebtStep>) -> int
    decreases steps.len(),
{
    if steps.len() == 0 {
        0
    } else {
        loans(steps.drop_last()) + match steps.last() {
            DebtStep::Lend(n) => n as int,
            _ => 0,
        }
    }
}

/// While the loans stay within `u64`, the debt is exactly what was lent
/// less what was paid and forgiven, and none of those is negative.
pub proof fn lemma_the_debt_is_lent_less_paid(steps: Seq<DebtStep>)
    requires
        loans(steps) <= u64::MAX,
    ensures
        ledger(steps).lent == loans(steps),
        ledger(steps).owed == ledger(steps).lent - ledger(steps).paid - ledger(steps).forgiven,
        ledger(steps).paid >= 0,
        ledger(steps).forgiven >= 0,
    decreases steps.len(),
{
    if steps.len() > 0 {
        let prev = steps.drop_last();
        assert(loans(prev) <= loans(steps)) by {
            match steps.last() {
                DebtStep::Lend(n) => {},
                _ => {},
            }
        }
        lemma_the_debt_is_lent_less_paid(prev);
    }
}

/// So a debtor never pays back more than was lent.
pub proof fn lemma_never_repaid_beyond_the_loans(steps: Seq<DebtStep>)
    requires
        loans(steps) <= u64::MAX,
    ensures
        ledger(steps).paid <= ledger(steps).lent,
{
    lemma_the_debt_is_lent_less_paid(steps);
}

/// A repayment takes at most the purse it is paid from, and at most what
/// is owed: a purse never goes below zero by a repayment.
pub proof fn lemma_a_repayment_fits_the_purse(steps: Seq<DebtStep>, offered: u64, purse: u64)
    ensures
        ledger(steps.push(DebtStep::Repay(offered, purse))).paid - ledger(steps).paid <= purse,
        ledger(steps.push(DebtStep::Repay(offered, purse))).paid - ledger(steps).paid
            <= ledger(steps).owed,
{
    assert(steps.push(DebtStep::Repay(offered, purse)).drop_last() =~= steps);
}

} // verus!
