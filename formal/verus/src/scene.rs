//! The scene director: one speaker at a time, in turn, up to a cap.
//!
//! Mirrors `crates/mud-supervisor/src/scene.rs`. The text between the
//! mirror markers must match the Rust source; only the spec clauses differ.
//!
//! - `next_turn`: of `n` cast members, a member named in the scene goes
//!   next, unless it just spoke; else the turn goes round in cast order.
//!   With two or more members, no one speaks twice in a row.
//! - `may_give_turn`: a turn goes out only when none is out, a player
//!   stands in the room, the cap is not reached and the budget is not
//!   spent.
//!
//! The director model folds any sequence of gives, ends and spends:
//! - the turns never pass the cap (`lemma_turns_never_pass_the_cap`);
//! - the holder is always a cast member (`lemma_the_holder_is_in_the_cast`);
//! - a give while a turn is out, with no player in the room, or past the
//!   budget changes nothing (`lemma_one_turn_at_a_time`,
//!   `lemma_no_turn_without_a_player`, `lemma_no_turn_past_the_budget`).
//!   So a scene never wakes an agent where the anti-chatter counter would
//!   count it as alone: the chatter proofs hold unchanged;
//! - with no names, every member gets a turn within `n` turns
//!   (`lemma_the_round_reaches_everyone`).
//!
//! No bound: comparisons, and one addition under its guard `last < n - 1`.

use vstd::prelude::*;

verus! {

// mirror-begin scene_consts
/// The fewest agent minds a player's act must reach to open a scene.
pub const MIN_SCENE_CAST: usize = 2;
// mirror-end scene_consts

pub open spec fn spec_next_turn(n: usize, last: usize, named: Option<usize>) -> usize {
    match named {
        Some(k) if k < n && k != last => k,
        _ => if n > 0 && last < n - 1 {
            (last + 1) as usize
        } else {
            0
        },
    }
}

// mirror-begin next_turn
/// Whose turn is next of `n` cast members, after `last` (`n` or more
/// before anyone has spoken). A member `named` in the scene goes first,
/// unless it just spoke. Otherwise the turn goes round in cast order.
#[must_use]
pub const fn next_turn(n: usize, last: usize, named: Option<usize>) -> (r: usize)
    ensures
        r == spec_next_turn(n, last, named),
        n > 0 ==> r < n,
        n >= 2 && last < n ==> r != last,
{
    match named {
        Some(k) if k < n && k != last => k,
        _ => {
            if n > 0 && last < n - 1 {
                last + 1
            } else {
                0
            }
        }
    }
}
// mirror-end next_turn

pub open spec fn spec_may_give(
    out: bool,
    player_here: bool,
    turns: u32,
    cap: u32,
    spent: u64,
    budget: u64,
) -> bool {
    !out && player_here && turns < cap && (budget == 0 || spent < budget)
}

// mirror-begin may_give_turn
/// Whether the director may give the next turn: no turn is `out`, a
/// player stands in the room, `turns` is under the `cap`, and the tokens
/// `spent` are under the `budget` (0: no limit).
#[must_use]
pub const fn may_give_turn(
    out: bool,
    player_here: bool,
    turns: u32,
    cap: u32,
    spent: u64,
    budget: u64,
) -> (r: bool)
    ensures
        r == spec_may_give(out, player_here, turns, cap, spent, budget),
{
    !out && player_here && turns < cap && (budget == 0 || spent < budget)
}
// mirror-end may_give_turn

/// One thing the director sees: a chance to give a turn (with whether a
/// player is here and who was named), the holder's wake ending (or its
/// turn timing out), or tokens the holder spent.
pub enum DirectorStep {
    Give(bool, Option<usize>),
    End,
    Spend(u64),
}

pub struct Director {
    pub holder: Option<usize>,
    pub last: usize,
    pub turns: u32,
    pub spent: u64,
}

pub open spec fn step(d: Director, s: DirectorStep, n: usize, cap: u32, budget: u64) -> Director {
    match s {
        DirectorStep::Give(player_here, named) => if spec_may_give(
            d.holder is Some,
            player_here,
            d.turns,
            cap,
            d.spent,
            budget,
        ) {
            Director {
                holder: Some(spec_next_turn(n, d.last, named)),
                last: d.last,
                turns: (d.turns + 1) as u32,
                spent: d.spent,
            }
        } else {
            d
        },
        DirectorStep::End => match d.holder {
            Some(h) => Director { holder: None, last: h, turns: d.turns, spent: d.spent },
            None => d,
        },
        DirectorStep::Spend(x) => Director {
            holder: d.holder,
            last: d.last,
            turns: d.turns,
            spent: if x > u64::MAX - d.spent {
                u64::MAX
            } else {
                (d.spent + x) as u64
            },
        },
    }
}

/// A scene as it opens: no one has spoken.
pub open spec fn opening(n: usize) -> Director {
    Director { holder: None, last: n, turns: 0, spent: 0 }
}

pub open spec fn run(steps: Seq<DirectorStep>, n: usize, cap: u32, budget: u64) -> Director
    decreases steps.len(),
{
    if steps.len() == 0 {
        opening(n)
    } else {
        step(run(steps.drop_last(), n, cap, budget), steps.last(), n, cap, budget)
    }
}

/// A scene never gives more turns than its cap.
pub proof fn lemma_turns_never_pass_the_cap(
    steps: Seq<DirectorStep>,
    n: usize,
    cap: u32,
    budget: u64,
)
    ensures
        run(steps, n, cap, budget).turns <= cap,
    decreases steps.len(),
{
    if steps.len() > 0 {
        lemma_turns_never_pass_the_cap(steps.drop_last(), n, cap, budget);
    }
}

/// The holder, and the last speaker once someone spoke, are cast members.
pub proof fn lemma_the_holder_is_in_the_cast(
    steps: Seq<DirectorStep>,
    n: usize,
    cap: u32,
    budget: u64,
)
    requires
        n > 0,
    ensures
        run(steps, n, cap, budget).holder matches Some(h) ==> h < n,
        run(steps, n, cap, budget).last <= n,
    decreases steps.len(),
{
    if steps.len() > 0 {
        lemma_the_holder_is_in_the_cast(steps.drop_last(), n, cap, budget);
    }
}

/// While a turn is out, no second turn goes out.
pub proof fn lemma_one_turn_at_a_time(
    d: Director,
    player_here: bool,
    named: Option<usize>,
    n: usize,
    cap: u32,
    budget: u64,
)
    requires
        d.holder is Some,
    ensures
        step(d, DirectorStep::Give(player_here, named), n, cap, budget) == d,
{
}

/// With no player in the room, no turn goes out.
pub proof fn lemma_no_turn_without_a_player(
    d: Director,
    named: Option<usize>,
    n: usize,
    cap: u32,
    budget: u64,
)
    ensures
        step(d, DirectorStep::Give(false, named), n, cap, budget) == d,
{
}

/// Once the tokens spent reach a budget, no turn goes out.
pub proof fn lemma_no_turn_past_the_budget(
    d: Director,
    player_here: bool,
    named: Option<usize>,
    n: usize,
    cap: u32,
    budget: u64,
)
    requires
        budget > 0,
        d.spent >= budget,
    ensures
        step(d, DirectorStep::Give(player_here, named), n, cap, budget) == d,
{
}

/// The speaker `k` turns after `last`, with no names.
pub open spec fn round(n: usize, last: usize, k: nat) -> usize
    decreases k,
{
    if k == 0 {
        last
    } else {
        spec_next_turn(n, round(n, last, (k - 1) as nat), None)
    }
}

/// Within one round, the turn walks the cast in order and wraps once.
pub proof fn lemma_the_round_walks_in_order(n: usize, last: usize, k: nat)
    requires
        last < n,
        k <= n,
    ensures
        round(n, last, k) == if last + k < n {
            last + k
        } else {
            last + k - n
        },
    decreases k,
{
    if k > 0 {
        lemma_the_round_walks_in_order(n, last, (k - 1) as nat);
    }
}

/// With no names, every member speaks within `n` turns of any speaker.
pub proof fn lemma_the_round_reaches_everyone(n: usize, last: usize, j: usize)
    requires
        last < n,
        j < n,
    ensures
        exists|k: nat| 1 <= k <= n && round(n, last, k) == j,
{
    let k: nat = if j > last {
        (j - last) as nat
    } else {
        (j + n - last) as nat
    };
    lemma_the_round_walks_in_order(n, last, k);
    assert(round(n, last, k) == j);
}

} // verus!
