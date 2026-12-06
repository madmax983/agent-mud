//! Story arcs (ADR 0025): a beat fires only in order, once, after its
//! wait and while its conditions hold.
//!
//! Mirrors `crates/mud-world/src/story.rs`. The text between the mirror
//! markers must match the Rust source; only the spec clauses differ.
//!
//! - `beat_due` says whether an arc's next beat may fire.
//! - `note_kept` says whether the DM's note to one cast member is kept.
//! - The arc model folds attempts to fire over an arc. Only the next beat
//!   ever fires, so the fired beats are always the arc's first beats in
//!   order, each once (`lemma_beats_fire_in_order_once`), the count never
//!   passes the arc's length (`lemma_never_past_the_end`), and each fired
//!   beat fired no sooner than its wait after the beat before it
//!   (`lemma_each_beat_waited`).

use vstd::prelude::*;

verus! {

// mirror-begin story_consts
/// The most beats one arc has.
pub const MAX_BEATS: usize = 12;
/// The most conditions one beat has.
pub const MAX_REQUIRES: usize = 4;
/// The most characters of the DM's note to one cast member.
pub const MAX_NOTE_CHARS: usize = 300;
// mirror-end story_consts

pub open spec fn spec_beat_due(
    fired: usize,
    total: usize,
    now_ms: u64,
    since_ms: u64,
    wait_ms: u64,
    holds: bool,
) -> bool {
    fired < total && holds && now_ms >= since_ms && now_ms - since_ms >= wait_ms
}

// mirror-begin beat_due
/// Whether the next beat of an arc is due: `fired` beats of `total` have
/// fired, its conditions `holds`, and `wait_ms` passed since `since_ms`,
/// the start of the arc or the beat before it.
#[must_use]
pub const fn beat_due(
    fired: usize,
    total: usize,
    now_ms: u64,
    since_ms: u64,
    wait_ms: u64,
    holds: bool,
) -> (r: bool)
    ensures
        r == spec_beat_due(fired, total, now_ms, since_ms, wait_ms, holds),
        r ==> fired < total && holds,
        r ==> now_ms as int >= since_ms as int + wait_ms as int,
{
    fired < total && holds && now_ms >= since_ms && now_ms - since_ms >= wait_ms
}
// mirror-end beat_due

// mirror-begin note_kept
/// Whether the DM's note to one cast member is kept: the beat cues that
/// member, and the note has 1 to `max_chars` characters.
#[must_use]
pub const fn note_kept(cued: bool, chars: usize, max_chars: usize) -> (r: bool)
    ensures
        r ==> cued,
        r ==> 0 < chars <= max_chars,
{
    cued && chars > 0 && chars <= max_chars
}
// mirror-end note_kept

/// One attempt to fire: the beat it names, when, and whether the beat's
/// conditions held then.
pub struct Attempt {
    pub beat: int,
    pub now: u64,
    pub holds: bool,
}

/// An arc: how many beats it has, when it started, and each beat's wait.
pub struct Arc {
    pub total: usize,
    pub started: u64,
    pub wait: Seq<u64>,
}

/// What fired: the index and the time of each fired beat, in order.
pub struct Fired {
    pub beats: Seq<int>,
    pub at: Seq<u64>,
}

pub open spec fn since(a: Arc, f: Fired) -> u64 {
    if f.at.len() == 0 {
        a.started
    } else {
        f.at.last()
    }
}

pub open spec fn wait_of(a: Arc, i: int) -> u64 {
    if 0 <= i < a.wait.len() {
        a.wait[i]
    } else {
        0
    }
}

/// One attempt, as `World::fire_beat` takes it: only the next beat, and
/// only when `beat_due` says so.
pub open spec fn try_fire(a: Arc, f: Fired, t: Attempt) -> Fired {
    let next = f.beats.len() as int;
    if f.beats.len() <= usize::MAX && t.beat == next && spec_beat_due(
        f.beats.len() as usize,
        a.total,
        t.now,
        since(a, f),
        wait_of(a, next),
        t.holds,
    ) {
        Fired { beats: f.beats.push(next), at: f.at.push(t.now) }
    } else {
        f
    }
}

/// The fired beats after `ts`, in order, from nothing.
pub open spec fn run(a: Arc, ts: Seq<Attempt>) -> Fired
    decreases ts.len(),
{
    if ts.len() == 0 {
        Fired { beats: Seq::empty(), at: Seq::empty() }
    } else {
        try_fire(a, run(a, ts.drop_last()), ts.last())
    }
}

/// What every reachable `Fired` keeps.
pub open spec fn good(a: Arc, f: Fired) -> bool {
    &&& f.beats.len() == f.at.len()
    &&& f.beats.len() <= a.total
    &&& forall|i: int| 0 <= i < f.beats.len() ==> f.beats[i] == i
    &&& forall|i: int|
        0 < i < f.at.len() ==> f.at[i] as int >= f.at[i - 1] as int + wait_of(a, i) as int
    &&& f.at.len() > 0 ==> f.at[0] as int >= a.started as int + wait_of(a, 0) as int
}

/// Every run keeps `good`.
pub proof fn lemma_runs_stay_good(a: Arc, ts: Seq<Attempt>)
    ensures
        good(a, run(a, ts)),
    decreases ts.len(),
{
    if ts.len() > 0 {
        lemma_runs_stay_good(a, ts.drop_last());
        let f = run(a, ts.drop_last());
        let g = run(a, ts);
        if g.beats.len() != f.beats.len() {
            assert(g.beats == f.beats.push(f.beats.len() as int));
            assert(g.at == f.at.push(ts.last().now));
            assert forall|i: int| 0 <= i < g.beats.len() implies g.beats[i] == i by {
                if i < f.beats.len() {
                    assert(g.beats[i] == f.beats[i]);
                }
            }
            assert forall|i: int| 0 < i < g.at.len() implies g.at[i] as int >= g.at[i - 1] as int
                + wait_of(a, i) as int by {
                if i < f.at.len() {
                    assert(g.at[i] == f.at[i]);
                    assert(g.at[i - 1] == f.at[i - 1]);
                } else {
                    assert(g.at[i - 1] == f.at.last());
                }
            }
        }
    }
}

/// The fired beats are the arc's first beats, in order, each once.
pub proof fn lemma_beats_fire_in_order_once(a: Arc, ts: Seq<Attempt>, i: int, j: int)
    requires
        0 <= i < j < run(a, ts).beats.len(),
    ensures
        run(a, ts).beats[i] == i,
        run(a, ts).beats[i] < run(a, ts).beats[j],
{
    lemma_runs_stay_good(a, ts);
}

/// No run fires more beats than the arc has.
pub proof fn lemma_never_past_the_end(a: Arc, ts: Seq<Attempt>)
    ensures
        run(a, ts).beats.len() <= a.total,
{
    lemma_runs_stay_good(a, ts);
}

/// Each fired beat fired no sooner than its wait after the one before it,
/// and the first no sooner than its wait after the arc started.
pub proof fn lemma_each_beat_waited(a: Arc, ts: Seq<Attempt>, i: int)
    requires
        0 < i < run(a, ts).at.len(),
    ensures
        run(a, ts).at[i] as int >= run(a, ts).at[i - 1] as int + wait_of(a, i) as int,
{
    lemma_runs_stay_good(a, ts);
}

} // verus!
