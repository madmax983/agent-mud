//! The lorebook (ADR 0020): which entries a wake carries, and who learns
//! an entry from speech.
//!
//! Mirrors `crates/mud-world/src/lore.rs`. The text between the mirror
//! markers must match the Rust source; only the spec clauses differ.
//!
//! - `lore_take`: a wake takes an entry only when the entity knows it, the
//!   wake names it by a key, fewer than `max_entries` are taken and its
//!   text fits what is left of `max_chars`. The pick model folds it over
//!   the pack's entries in order: every taken entry is known and named
//!   (`lemma_only_known_entries_are_taken`), and the text taken never
//!   passes `max_chars` nor the count `max_entries`
//!   (`lemma_the_pick_keeps_its_budget`).
//! - `lore_learns`: a hearer learns an entry from a line of speech only
//!   when the speaker knows it, the entry spreads, the line names it, the
//!   hearer stands in the speaker's room and is not a mob. The walk model
//!   (entities that move and speak) shows that a rumour walks: an entity
//!   that stays in one room, into which no one who knows the entry ever
//!   comes, never learns it, whatever is said elsewhere
//!   (`lemma_a_rumour_travels_only_on_foot`).
//!
//! No arithmetic in the kernels but one subtraction, guarded.

use vstd::prelude::*;

verus! {

// mirror-begin lore_consts
/// The most lore entries one wake carries.
pub const MAX_LORE_ENTRIES: usize = 4;
/// The most characters of lore text one wake carries.
pub const MAX_LORE_CHARS: u32 = 1200;
// mirror-end lore_consts

pub open spec fn spec_lore_take(
    known: bool,
    named: bool,
    cost: u32,
    used: u32,
    taken: usize,
    max_chars: u32,
    max_entries: usize,
) -> bool {
    known && named && taken < max_entries && cost <= max_chars && used <= max_chars - cost
}

// mirror-begin lore_take
/// Whether a wake takes one more lore entry: the entity knows it, the
/// wake names it by a key, fewer than `max_entries` are taken, and its
/// `cost` in characters fits what `used` leaves of `max_chars`.
#[must_use]
pub const fn lore_take(
    known: bool,
    named: bool,
    cost: u32,
    used: u32,
    taken: usize,
    max_chars: u32,
    max_entries: usize,
) -> (r: bool)
    ensures
        r == spec_lore_take(known, named, cost, used, taken, max_chars, max_entries),
        r ==> known && named,
        r ==> used + cost <= max_chars && taken + 1 <= max_entries,
{
    known && named && taken < max_entries && cost <= max_chars && used <= max_chars - cost
}
// mirror-end lore_take

pub open spec fn spec_lore_learns(
    speaker_knows: bool,
    spreads: bool,
    named: bool,
    same_room: bool,
    hearer_is_mob: bool,
) -> bool {
    speaker_knows && spreads && named && same_room && !hearer_is_mob
}

// mirror-begin lore_learns
/// Whether a hearer learns an entry from one line of speech: the speaker
/// knows it, the entry spreads, the line names it by a key, and the
/// hearer stands in the speaker's room and is not a mob.
#[must_use]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "each flag is one fact of the proved rule"
)]
pub const fn lore_learns(
    speaker_knows: bool,
    spreads: bool,
    named: bool,
    same_room: bool,
    hearer_is_mob: bool,
) -> (r: bool)
    ensures
        r == spec_lore_learns(speaker_knows, spreads, named, same_room, hearer_is_mob),
        r ==> speaker_knows && same_room,
{
    speaker_knows && spreads && named && same_room && !hearer_is_mob
}
// mirror-end lore_learns

/// One entry as a wake sees it.
pub struct Entry {
    pub known: bool,
    pub named: bool,
    pub cost: u32,
}

/// The characters used and the entries taken after the pick saw `es`, in
/// order, from nothing.
pub open spec fn pick_state(es: Seq<Entry>, max_chars: u32, max_entries: usize) -> (u32, usize)
    decreases es.len(),
{
    if es.len() == 0 {
        (0, 0)
    } else {
        let (used, taken) = pick_state(es.drop_last(), max_chars, max_entries);
        let e = es.last();
        if spec_lore_take(e.known, e.named, e.cost, used, taken, max_chars, max_entries) {
            ((used + e.cost) as u32, (taken + 1) as usize)
        } else {
            (used, taken)
        }
    }
}

/// Whether the pick takes entry `i` of `es`.
pub open spec fn takes(es: Seq<Entry>, i: int, max_chars: u32, max_entries: usize) -> bool {
    0 <= i < es.len() && {
        let (used, taken) = pick_state(es.take(i), max_chars, max_entries);
        spec_lore_take(es[i].known, es[i].named, es[i].cost, used, taken, max_chars, max_entries)
    }
}

/// The pick never passes its budget: the characters taken stay within
/// `max_chars`, and the entries taken within `max_entries`.
pub proof fn lemma_the_pick_keeps_its_budget(es: Seq<Entry>, max_chars: u32, max_entries: usize)
    ensures
        pick_state(es, max_chars, max_entries).0 <= max_chars,
        pick_state(es, max_chars, max_entries).1 <= max_entries,
    decreases es.len(),
{
    if es.len() > 0 {
        lemma_the_pick_keeps_its_budget(es.drop_last(), max_chars, max_entries);
    }
}

/// Every entry the pick takes is one the entity knows and the wake names:
/// a character never receives an entry it does not know.
pub proof fn lemma_only_known_entries_are_taken(
    es: Seq<Entry>,
    i: int,
    max_chars: u32,
    max_entries: usize,
)
    requires
        takes(es, i, max_chars, max_entries),
    ensures
        es[i].known,
        es[i].named,
{
}

/// The pick over `es` takes its last entry exactly when `takes` says so,
/// so the fold and the per-entry view agree.
pub proof fn lemma_the_fold_takes_what_takes_says(es: Seq<Entry>, max_chars: u32, max_entries: usize)
    requires
        es.len() > 0,
    ensures
        takes(es, es.len() - 1, max_chars, max_entries) ==> pick_state(es, max_chars, max_entries).1
            == pick_state(es.drop_last(), max_chars, max_entries).1 + 1,
        !takes(es, es.len() - 1, max_chars, max_entries) ==> pick_state(es, max_chars, max_entries)
            == pick_state(es.drop_last(), max_chars, max_entries),
{
    assert(es.take(es.len() - 1) =~= es.drop_last());
}

/// Where each entity stands and whether it knows the entry.
pub struct Walk {
    pub pos: Seq<int>,
    pub known: Seq<bool>,
}

/// One step of play: an entity walks to a room, or says a line that names
/// the entry or not.
pub enum Step {
    Move(int, int),
    Say(int, bool),
}

/// The world after one step. A line reaches the entities in the speaker's
/// room, and each learns by `lore_learns`.
pub open spec fn walk_step(w: Walk, mob: Seq<bool>, spreads: bool, s: Step) -> Walk {
    match s {
        Step::Move(e, room) => {
            if 0 <= e < w.pos.len() {
                Walk { pos: w.pos.update(e, room), known: w.known }
            } else {
                w
            }
        },
        Step::Say(e, named) => {
            if 0 <= e < w.pos.len() {
                Walk {
                    pos: w.pos,
                    known: Seq::new(
                        w.known.len(),
                        |h: int|
                            w.known[h] || (h != e && spec_lore_learns(
                                w.known[e],
                                spreads,
                                named,
                                w.pos[h] == w.pos[e],
                                mob[h],
                            )),
                    ),
                }
            } else {
                w
            }
        },
    }
}

/// The world after `steps`.
pub open spec fn walk(w: Walk, mob: Seq<bool>, spreads: bool, steps: Seq<Step>) -> Walk
    decreases steps.len(),
{
    if steps.len() == 0 {
        w
    } else {
        walk_step(walk(w, mob, spreads, steps.drop_last()), mob, spreads, steps.last())
    }
}

/// Walking and speaking never changes how many entities there are.
pub proof fn lemma_walk_keeps_the_cast(w: Walk, mob: Seq<bool>, spreads: bool, steps: Seq<Step>)
    requires
        w.pos.len() == w.known.len(),
    ensures
        walk(w, mob, spreads, steps).pos.len() == w.pos.len(),
        walk(w, mob, spreads, steps).known.len() == w.known.len(),
    decreases steps.len(),
{
    if steps.len() > 0 {
        lemma_walk_keeps_the_cast(w, mob, spreads, steps.drop_last());
    }
}

/// A rumour travels only on foot. Take an entity `h` that does not know
/// the entry and stays in `room` all along. If no entity that knows the
/// entry stands in `room` before any step, `h` never learns it, whatever
/// is said anywhere else.
pub proof fn lemma_a_rumour_travels_only_on_foot(
    w: Walk,
    mob: Seq<bool>,
    spreads: bool,
    steps: Seq<Step>,
    room: int,
    h: int,
)
    requires
        w.pos.len() == w.known.len(),
        mob.len() == w.pos.len(),
        0 <= h < w.pos.len(),
        !w.known[h],
        forall|i: int| 0 <= i <= steps.len() ==> #[trigger] walk(w, mob, spreads, steps.take(i)).pos[h] == room,
        forall|i: int, e: int|
            0 <= i < steps.len() && 0 <= e < w.pos.len() && #[trigger] walk(
                w,
                mob,
                spreads,
                steps.take(i),
            ).known[e] ==> walk(w, mob, spreads, steps.take(i)).pos[e] != room,
    ensures
        !walk(w, mob, spreads, steps).known[h],
    decreases steps.len(),
{
    if steps.len() > 0 {
        let prev = steps.drop_last();
        assert forall|i: int| 0 <= i <= prev.len() implies prev.take(i) =~= steps.take(i) by {}
        assert forall|i: int| 0 <= i <= prev.len() implies #[trigger] walk(w, mob, spreads, prev.take(i)).pos[h] == room by {
            assert(prev.take(i) =~= steps.take(i));
        }
        assert forall|i: int, e: int|
            0 <= i < prev.len() && 0 <= e < w.pos.len() && #[trigger] walk(
                w,
                mob,
                spreads,
                prev.take(i),
            ).known[e] implies walk(w, mob, spreads, prev.take(i)).pos[e] != room by {
            assert(prev.take(i) =~= steps.take(i));
        }
        lemma_a_rumour_travels_only_on_foot(w, mob, spreads, prev, room, h);
        lemma_walk_keeps_the_cast(w, mob, spreads, prev);
        let last_i = prev.len() as int;
        assert(steps.take(last_i) =~= prev);
        assert(steps.take(steps.len() as int) =~= steps);
        let before = walk(w, mob, spreads, prev);
        assert(before.pos[h] == room);
        match steps.last() {
            Step::Move(e, r) => {},
            Step::Say(e, named) => {
                if 0 <= e < before.pos.len() && before.known[e] {
                    assert(before.pos[e] != room);
                }
            },
        }
    }
}

} // verus!
