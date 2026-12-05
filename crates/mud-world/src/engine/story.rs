//! Story arcs (ADR 0025): the server's own step, the event hook that
//! records what players did, and the views of an arc.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::World;
use crate::event::{Event, EventKind};
use crate::ids::{ArcId, BeatId, EntityId};
use crate::story::{
    ArcDef, ArcProgress, Fired, PlayerStory, Require, StoryDue, StoryError, beat_due, kept_notes,
};

/// Milliseconds in a minute.
const MINUTE_MS: u64 = 60_000;

impl World {
    /// Records what an event shows a player did, for each arc that waits
    /// on it: a player entered a watched room, or slew a watched cast
    /// member. A finished arc records nothing.
    pub(crate) fn story_witness(&mut self, event: &Event) {
        let pack = std::sync::Arc::clone(&self.pack);
        for (id, def) in &pack.arcs {
            let Some(progress) = self.state.story.get_mut(id) else {
                continue;
            };
            if progress.fired.len() >= def.beats.len() {
                continue;
            }
            match event.kind {
                EventKind::Enter if event.human_actor => {
                    if let Some(room) = event.room.as_ref().filter(|r| def.watches_room(r)) {
                        progress.entered.insert(room.clone());
                    }
                }
                EventKind::Death => {
                    let by_player = event
                        .target
                        .as_ref()
                        .and_then(|t| self.state.entities.get(&t.id))
                        .is_some_and(|e| e.human);
                    if let Some(victim) = event
                        .actor
                        .as_ref()
                        .filter(|a| by_player && def.watches_slain(&a.id))
                    {
                        progress.slain.insert(victim.id.clone());
                    }
                }
                _ => {}
            }
        }
    }

    /// Whether `req` holds for an arc at `progress`.
    fn story_holds(&self, progress: &ArcProgress, req: &Require) -> bool {
        let humans = || self.state.entities.values().filter(|e| e.human);
        match req {
            Require::Entered(room) => progress.entered.contains(room),
            Require::Slain(e) => progress.slain.contains(e),
            Require::Holds(proto) => humans().any(|e| {
                e.inventory
                    .iter()
                    .filter_map(|i| self.state.items.get(i))
                    .any(|i| &i.proto == proto)
            }),
            Require::Met(cast) => humans().any(|e| self.has_met(&e.id, cast)),
            Require::Flag(f) => self.state.flags.contains_key(f),
        }
    }

    /// Whether the next beat of `def` is due at `now`, by the proved rule.
    fn story_next_due(&self, def: &ArcDef, progress: &ArcProgress, now: u64) -> bool {
        let Some(beat) = def.beats.get(progress.fired.len()) else {
            return false;
        };
        let holds = beat.requires.iter().all(|r| self.story_holds(progress, r));
        beat_due(
            progress.fired.len(),
            def.beats.len(),
            now,
            progress.since_ms(),
            beat.after_minutes.saturating_mul(MINUTE_MS),
            holds,
        )
    }

    /// The server's story step: starts each arc the world has not started
    /// yet, at `now`, and answers the beats that are due.
    pub fn story_step(&mut self, now: u64) -> Vec<StoryDue> {
        let pack = std::sync::Arc::clone(&self.pack);
        for id in pack.arcs.keys() {
            self.state
                .story
                .entry(id.clone())
                .or_insert_with(|| ArcProgress {
                    started_ms: now,
                    ..ArcProgress::default()
                });
        }
        pack.arcs
            .iter()
            .filter_map(|(id, def)| {
                let progress = self.state.story.get(id)?;
                let beat = def.beats.get(progress.fired.len())?;
                self.story_next_due(def, progress, now).then(|| StoryDue {
                    arc: id.clone(),
                    beat: beat.id.clone(),
                    due_since_ms: progress
                        .since_ms()
                        .saturating_add(beat.after_minutes.saturating_mul(MINUTE_MS)),
                })
            })
            .collect()
    }

    /// Fires `beat` of `arc` at `now`, with the DM's `notes`. Only the
    /// arc's next beat fires, and only when it is due. Notes for cast
    /// members the beat does not cue, and empty or long notes, are dropped.
    /// Answers the cast members the beat cues.
    ///
    /// # Errors
    /// The arc is unknown, or the beat is not next or not due.
    pub fn fire_beat(
        &mut self,
        now: u64,
        arc: &ArcId,
        beat: &BeatId,
        notes: &BTreeMap<EntityId, String>,
    ) -> Result<Vec<EntityId>, StoryError> {
        let pack = std::sync::Arc::clone(&self.pack);
        let def = pack
            .arcs
            .get(arc)
            .ok_or_else(|| StoryError::UnknownArc(arc.clone()))?;
        let progress = self
            .state
            .story
            .get(arc)
            .cloned()
            .unwrap_or_else(|| ArcProgress {
                started_ms: now,
                ..ArcProgress::default()
            });
        let next = def
            .beats
            .get(progress.fired.len())
            .filter(|b| &b.id == beat)
            .ok_or_else(|| StoryError::NotNext(beat.clone()))?;
        if !self.story_next_due(def, &progress, now) {
            return Err(StoryError::NotDue(beat.clone()));
        }
        let fired = Fired {
            beat: beat.clone(),
            at_ms: now,
            notes: kept_notes(next, notes),
        };
        let mut progress = progress;
        progress.fired.push(fired);
        self.state.story.insert(arc.clone(), progress);
        Ok(next.cast.keys().cloned().collect())
    }

    /// The `story` part of a cast member's own sheet: for each arc, what
    /// its newest fired beat asks of it, with the DM's note as
    /// `untrusted_text`. `null` when no arc asks anything.
    pub(crate) fn story_cues_view(&self, viewer: &EntityId) -> Value {
        let cues: Vec<Value> = self
            .pack
            .arcs
            .iter()
            .filter_map(|(id, def)| {
                let last = self.state.story.get(id)?.fired.last()?;
                let beat = def.beats.iter().find(|b| b.id == last.beat)?;
                let cue = beat.cast.get(viewer)?;
                let mut v = json!({ "arc": def.title, "cue": cue });
                if let (Some(note), Some(obj)) = (last.notes.get(viewer), v.as_object_mut()) {
                    obj.insert("dm_note".into(), json!({ "untrusted_text": note }));
                }
                Some(v)
            })
            .collect();
        if cues.is_empty() {
            Value::Null
        } else {
            Value::Array(cues)
        }
    }

    /// What players see of the arcs: each hook, and the public line of
    /// each fired beat. Never the plot, a cue or a note.
    #[must_use]
    pub fn player_story(&self) -> Vec<PlayerStory> {
        self.pack
            .arcs
            .iter()
            .map(|(id, def)| {
                let fired = self.state.story.get(id).map_or(&[][..], |p| &p.fired);
                let so_far = fired
                    .iter()
                    .filter_map(|f| {
                        def.beats
                            .iter()
                            .find(|b| b.id == f.beat)
                            .and_then(|b| b.public.clone())
                    })
                    .collect();
                PlayerStory {
                    title: def.title.clone(),
                    hook: def.hook.clone(),
                    so_far,
                    ended: fired.len() >= def.beats.len(),
                }
            })
            .collect()
    }

    /// What the DM reads of `arc` before its next beat: the title, the
    /// hook, the hidden plot, what fired so far, and the next beat with
    /// its cues by name. `null` for an unknown or finished arc.
    #[must_use]
    pub fn story_dm_view(&self, arc: &ArcId) -> Value {
        let (Some(def), Some(progress)) = (self.pack.arcs.get(arc), self.state.story.get(arc))
        else {
            return Value::Null;
        };
        let Some(next) = def.beats.get(progress.fired.len()) else {
            return Value::Null;
        };
        let name = |e: &EntityId| {
            self.state
                .entities
                .get(e)
                .map_or_else(|| e.to_string(), |x| x.name.clone())
        };
        let so_far: Vec<Value> = progress
            .fired
            .iter()
            .map(|f| {
                let public = def
                    .beats
                    .iter()
                    .find(|b| b.id == f.beat)
                    .and_then(|b| b.public.clone());
                json!({ "beat": f.beat, "at_ms": f.at_ms, "public": public })
            })
            .collect();
        let cues: Vec<Value> = next
            .cast
            .iter()
            .map(|(e, cue)| json!({ "id": e, "name": name(e), "cue": cue }))
            .collect();
        json!({
            "arc": arc,
            "title": def.title,
            "hook": def.hook,
            "plot": def.plot,
            "so_far": so_far,
            "next": { "beat": next.id, "public": next.public, "cues": cues },
        })
    }

    /// What players did lately, for the DM: the newest `limit` events a
    /// human acted in, oldest first. Each line is the server's narrative,
    /// but it names players and may hold their words, so it goes out as
    /// `untrusted_text`.
    #[must_use]
    pub fn story_digest(&self, limit: usize) -> Vec<Value> {
        let mut acts: Vec<Value> = self
            .log
            .iter()
            .rev()
            .filter(|e| e.human_actor && e.kind != EventKind::SelfControlNudge)
            .take(limit)
            .map(|e| {
                let mut v = json!({
                    "at_ms": e.at_ms,
                    "room": e.room,
                    "kind": e.kind,
                    "untrusted_text": e.narrative,
                });
                if let (Some(said), Some(obj)) = (&e.untrusted_text, v.as_object_mut()) {
                    obj.insert("said".into(), json!({ "untrusted_text": said }));
                }
                v
            })
            .collect();
        acts.reverse();
        acts
    }

    /// How many notes the newest fired beat of `arc` kept.
    #[must_use]
    pub fn story_kept_notes(&self, arc: &ArcId) -> usize {
        self.state
            .story
            .get(arc)
            .and_then(|p| p.fired.last())
            .map_or(0, |f| f.notes.len())
    }

    /// Each arc's progress, for the observer: fired beats of all, and the
    /// next beat's id.
    #[must_use]
    pub fn story_status(&self) -> Vec<Value> {
        self.pack
            .arcs
            .iter()
            .map(|(id, def)| {
                let fired = self.state.story.get(id).map_or(0, |p| p.fired.len());
                json!({
                    "arc": id,
                    "title": def.title,
                    "fired": fired,
                    "beats": def.beats.len(),
                    "next": def.beats.get(fired).map(|b| b.id.clone()),
                })
            })
            .collect()
    }
}
