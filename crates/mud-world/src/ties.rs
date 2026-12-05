//! Ties in code (ADR 0021): who met whom, who owes whom, who swore what.
//!
//! These are facts, so the server keeps them, as it keeps HP and coin.
//! A mind keeps only its feelings about them. Each comes from a command:
//! speech, a gift or a trade meets; `lend` and `repay` move coin and the
//! debt with it; `forgive` drops a debt; `swear` and `release` make and
//! end an oath. Each wake shows its entity its own ties in `you`. The debt
//! kernels are proved in `formal/verus/src/ties.rs`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::EntityId;

// mirror-begin ties_consts
/// The most oaths one entity has sworn at once.
pub const MAX_OATHS: usize = 8;
/// The most entries a sheet lists for each kind of tie.
pub const MAX_TIES_SHOWN: usize = 12;
// mirror-end ties_consts

// mirror-begin debt_after_lend
/// What a debtor owes after a loan of `amount` more, saturating.
#[must_use]
pub const fn debt_after_lend(owed: u64, amount: u64) -> u64 {
    if amount > u64::MAX - owed {
        u64::MAX
    } else {
        owed + amount
    }
}
// mirror-end debt_after_lend

// mirror-begin repay_amount
/// What a repayment pays: the `offered` amount, but never more than is
/// `owed`, nor more than the payer's `purse`.
#[must_use]
pub const fn repay_amount(owed: u64, offered: u64, purse: u64) -> u64 {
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

/// An oath one entity swore to another. Its words are the swearer's own:
/// `untrusted_text` wherever a view shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Oath {
    /// Who swore it.
    pub by: EntityId,
    /// To whom.
    pub to: EntityId,
    /// The words.
    pub text: String,
    /// When, by the game clock.
    pub at_ms: u64,
}

/// Every tie in the world. No view shows another entity's ties.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ties {
    /// Who met whom, and when last: both ways.
    pub met: BTreeMap<EntityId, BTreeMap<EntityId, u64>>,
    /// What each debtor owes each creditor; never zero.
    pub debts: BTreeMap<EntityId, BTreeMap<EntityId, u64>>,
    /// The oaths in force, oldest first; one per swearer and recipient.
    pub oaths: Vec<Oath>,
}

impl Ties {
    /// Records that `a` and `b` met at `now`.
    pub fn meet(&mut self, a: &EntityId, b: &EntityId, now: u64) {
        if a == b {
            return;
        }
        self.met
            .entry(a.clone())
            .or_default()
            .insert(b.clone(), now);
        self.met
            .entry(b.clone())
            .or_default()
            .insert(a.clone(), now);
    }

    /// What `debtor` owes `creditor`.
    #[must_use]
    pub fn owed(&self, debtor: &EntityId, creditor: &EntityId) -> u64 {
        self.debts
            .get(debtor)
            .and_then(|m| m.get(creditor))
            .copied()
            .unwrap_or(0)
    }

    /// Sets what `debtor` owes `creditor`; zero drops the debt.
    pub fn set_owed(&mut self, debtor: &EntityId, creditor: &EntityId, owed: u64) {
        if owed == 0 {
            if let Some(m) = self.debts.get_mut(debtor) {
                m.remove(creditor);
                if m.is_empty() {
                    self.debts.remove(debtor);
                }
            }
        } else {
            self.debts
                .entry(debtor.clone())
                .or_default()
                .insert(creditor.clone(), owed);
        }
    }

    /// The oaths `by` has sworn.
    pub fn sworn_by<'a>(&'a self, by: &'a EntityId) -> impl Iterator<Item = &'a Oath> + 'a {
        self.oaths.iter().filter(move |o| &o.by == by)
    }
}

#[cfg(test)]
mod tests;
