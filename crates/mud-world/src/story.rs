//! Story arcs of a pack (ADR 0025): authored plots that play out over
//! real days.
//!
//! A pack may ship `arcs.toml`. An arc has a title, a hook that players
//! see, a hidden plot for the DM, and beats in order. A beat waits for its
//! time (`after_minutes` since the arc started or the beat before it) and
//! for its conditions, which code checks against the world: a player
//! entered a room, a player slew a cast member, a player holds an item, a
//! player met a cast member, or a world flag is set. A due beat fires only
//! when the server fires it ([`crate::World::fire_beat`]). A model never
//! moves an arc: the DM only says when, and adds a short note for each
//! cast member the beat cues.
//!
//! A fired beat cues cast members: each finds the pack's cue, and the DM's
//! note as `untrusted_text`, on its own sheet until the next beat of the
//! arc. Players see the hook and the `public` line of each fired beat
//! with `ooc story`. Neither shows the plot. [`beat_due`] is proved in
//! `formal/verus/src/story.rs`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ids::{ArcId, BeatId, EntityId, ProtoId, RoomId};

// mirror-begin story_consts
/// The most beats one arc has.
pub const MAX_BEATS: usize = 12;
/// The most conditions one beat has.
pub const MAX_REQUIRES: usize = 4;
/// The most characters of the DM's note to one cast member.
pub const MAX_NOTE_CHARS: usize = 300;
// mirror-end story_consts

/// The most characters of an arc's title.
pub const MAX_TITLE_CHARS: usize = 80;
/// The most characters of a hook, and of a beat's public line.
pub const MAX_PUBLIC_CHARS: usize = 600;
/// The most characters of an arc's hidden plot.
pub const MAX_PLOT_CHARS: usize = 2000;
/// The most characters of one cue.
pub const MAX_CUE_CHARS: usize = 400;
/// The longest wait of a beat: 30 days, in minutes.
pub const MAX_AFTER_MINUTES: u64 = 30 * 24 * 60;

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
) -> bool {
    fired < total && holds && now_ms >= since_ms && now_ms - since_ms >= wait_ms
}
// mirror-end beat_due

// mirror-begin note_kept
/// Whether the DM's note to one cast member is kept: the beat cues that
/// member, and the note has 1 to `max_chars` characters.
#[must_use]
pub const fn note_kept(cued: bool, chars: usize, max_chars: usize) -> bool {
    cued && chars > 0 && chars <= max_chars
}
// mirror-end note_kept

/// One condition of a beat. Each names something a player did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Require {
    /// A player entered this room since the arc started.
    Entered(RoomId),
    /// A player slew this cast member since the arc started.
    Slain(EntityId),
    /// A player carries an item of this prototype now.
    Holds(ProtoId),
    /// A player has met this cast member (ADR 0021).
    Met(EntityId),
    /// This world flag is set now.
    Flag(String),
}

/// One beat of an arc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeatDef {
    /// Its id, unique in the arc.
    pub id: BeatId,
    /// The minutes it waits after the arc started or the beat before it.
    #[serde(default)]
    pub after_minutes: u64,
    /// What players must have done. All must hold.
    #[serde(default)]
    pub requires: Vec<Require>,
    /// What players hear of it once it fires, if anything.
    #[serde(default)]
    pub public: Option<String>,
    /// What it asks of each cast member it cues: the pack's words.
    #[serde(default)]
    pub cast: BTreeMap<EntityId, String>,
}

/// One arc of `arcs.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArcDef {
    /// Its title.
    pub title: String,
    /// What players see before anything happens.
    pub hook: String,
    /// The hidden plot: the DM reads it, nobody else does.
    pub plot: String,
    /// The beats, in the order they fire.
    pub beats: Vec<BeatDef>,
}

/// The raw `arcs.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArcsFile {
    /// The arcs, by id.
    #[serde(default)]
    pub arc: BTreeMap<ArcId, ArcDef>,
}

/// What a pack check needs to know of the rest of the pack.
pub struct PackRefs<'a> {
    /// Whether a room exists.
    pub room: &'a dyn Fn(&RoomId) -> bool,
    /// Whether a cast member exists.
    pub cast: &'a dyn Fn(&EntityId) -> bool,
    /// Whether a cast member may be cued: a mind that is not a player.
    pub cueable: &'a dyn Fn(&EntityId) -> bool,
    /// Whether an item prototype exists.
    pub proto: &'a dyn Fn(&ProtoId) -> bool,
}

fn chars_in(s: &str, max: usize) -> bool {
    let n = s.trim().chars().count();
    n > 0 && n <= max
}

fn id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl ArcDef {
    /// What is wrong with the arc `id`.
    #[must_use]
    pub fn problems(&self, id: &ArcId, refs: &PackRefs<'_>) -> Vec<String> {
        let mut out = Vec::new();
        if !id_ok(id.as_str()) {
            out.push(format!(
                "arc {id}: an id is lower case letters, digits and _"
            ));
        }
        if !chars_in(&self.title, MAX_TITLE_CHARS) {
            out.push(format!(
                "arc {id} title needs 1 to {MAX_TITLE_CHARS} characters"
            ));
        }
        if !chars_in(&self.hook, MAX_PUBLIC_CHARS) {
            out.push(format!(
                "arc {id} hook needs 1 to {MAX_PUBLIC_CHARS} characters"
            ));
        }
        if !chars_in(&self.plot, MAX_PLOT_CHARS) {
            out.push(format!(
                "arc {id} plot needs 1 to {MAX_PLOT_CHARS} characters"
            ));
        }
        if self.beats.is_empty() || self.beats.len() > MAX_BEATS {
            out.push(format!("arc {id} needs 1 to {MAX_BEATS} beats"));
        }
        let mut seen = BTreeSet::new();
        for b in &self.beats {
            out.extend(b.problems(id, refs));
            if !seen.insert(&b.id) {
                out.push(format!("arc {id} has two beats {}", b.id));
            }
        }
        out
    }

    fn requires(&self) -> impl Iterator<Item = &Require> {
        self.beats.iter().flat_map(|b| &b.requires)
    }

    /// Whether an `entered` condition names `room`.
    #[must_use]
    pub fn watches_room(&self, room: &RoomId) -> bool {
        self.requires()
            .any(|r| matches!(r, Require::Entered(x) if x == room))
    }

    /// Whether a `slain` condition names `who`.
    #[must_use]
    pub fn watches_slain(&self, who: &EntityId) -> bool {
        self.requires()
            .any(|r| matches!(r, Require::Slain(e) if e == who))
    }
}

impl BeatDef {
    fn problems(&self, arc: &ArcId, refs: &PackRefs<'_>) -> Vec<String> {
        let id = &self.id;
        let mut out = Vec::new();
        if !id_ok(id.as_str()) {
            out.push(format!(
                "arc {arc} beat {id}: an id is lower case letters, digits and _"
            ));
        }
        if self.after_minutes > MAX_AFTER_MINUTES {
            out.push(format!(
                "arc {arc} beat {id} waits more than {MAX_AFTER_MINUTES} minutes"
            ));
        }
        if self.requires.len() > MAX_REQUIRES {
            out.push(format!(
                "arc {arc} beat {id} has more than {MAX_REQUIRES} conditions"
            ));
        }
        for r in &self.requires {
            let bad = match r {
                Require::Entered(room) => (!(refs.room)(room)).then(|| format!("room {room}")),
                Require::Slain(e) | Require::Met(e) => {
                    (!(refs.cast)(e)).then(|| format!("cast {e}"))
                }
                Require::Holds(p) => (!(refs.proto)(p)).then(|| format!("item {p}")),
                Require::Flag(f) => (!chars_in(f, 64)).then(|| "an empty flag".to_owned()),
            };
            if let Some(what) = bad {
                out.push(format!("arc {arc} beat {id} names unknown {what}"));
            }
        }
        if let Some(p) = &self.public
            && !chars_in(p, MAX_PUBLIC_CHARS)
        {
            out.push(format!(
                "arc {arc} beat {id} public needs 1 to {MAX_PUBLIC_CHARS} characters"
            ));
        }
        for (e, cue) in &self.cast {
            if !(refs.cast)(e) {
                out.push(format!("arc {arc} beat {id} cues unknown cast {e}"));
            } else if !(refs.cueable)(e) {
                out.push(format!(
                    "arc {arc} beat {id} cues {e}, which no mind plays or a player plays"
                ));
            }
            if !chars_in(cue, MAX_CUE_CHARS) {
                out.push(format!(
                    "arc {arc} beat {id} cue for {e} needs 1 to {MAX_CUE_CHARS} characters"
                ));
            }
        }
        if self.cast.is_empty() && self.public.is_none() {
            out.push(format!(
                "arc {arc} beat {id} does nothing: give it a cast cue or a public line"
            ));
        }
        out
    }
}

/// One fired beat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fired {
    /// The beat.
    pub beat: BeatId,
    /// When it fired.
    pub at_ms: u64,
    /// The DM's note to each cast member it cues. Model text, so every
    /// view puts it in `untrusted_text`.
    #[serde(default)]
    pub notes: BTreeMap<EntityId, String>,
}

/// How far one arc has come. No view shows it whole.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArcProgress {
    /// When the arc started: the first time the server looked at it.
    pub started_ms: u64,
    /// The beats that fired, in order.
    #[serde(default)]
    pub fired: Vec<Fired>,
    /// The watched rooms a player entered since the arc started.
    #[serde(default)]
    pub entered: BTreeSet<RoomId>,
    /// The watched cast members a player slew since the arc started.
    #[serde(default)]
    pub slain: BTreeSet<EntityId>,
}

impl ArcProgress {
    /// When the next beat's wait starts: the last fired beat, or the start.
    #[must_use]
    pub fn since_ms(&self) -> u64 {
        self.fired.last().map_or(self.started_ms, |f| f.at_ms)
    }
}

/// A beat that is due now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryDue {
    /// The arc.
    pub arc: ArcId,
    /// The beat.
    pub beat: BeatId,
    /// When it came due, at the earliest: the end of its wait.
    pub due_since_ms: u64,
}

/// Why a beat did not fire.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoryError {
    /// The pack has no such arc.
    #[error("no arc {0}")]
    UnknownArc(ArcId),
    /// The beat is not the arc's next beat.
    #[error("{0} is not the next beat")]
    NotNext(BeatId),
    /// The next beat is not due yet.
    #[error("{0} is not due")]
    NotDue(BeatId),
}

/// What players see of one arc: its hook, and what happened so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerStory {
    /// The title.
    pub title: String,
    /// The hook.
    pub hook: String,
    /// The public line of each fired beat that has one, in order.
    pub so_far: Vec<String>,
    /// Whether every beat fired.
    pub ended: bool,
}

/// The DM's note, as kept: trimmed, and only for cued cast members
/// ([`note_kept`]).
#[must_use]
pub fn kept_notes(
    beat: &BeatDef,
    notes: &BTreeMap<EntityId, String>,
) -> BTreeMap<EntityId, String> {
    notes
        .iter()
        .filter_map(|(e, n)| {
            let n = n.trim();
            note_kept(beat.cast.contains_key(e), n.chars().count(), MAX_NOTE_CHARS)
                .then(|| (e.clone(), n.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests;
