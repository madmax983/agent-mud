//! The router's side of the scene director (ADR 0022).
//!
//! A player's act that reaches two or more agent minds in one room opens
//! a scene there. While it is open, every wake a member would get from an
//! event in that room waits in the scene, and the director gives one
//! member the turn at a time ([`Router::direct_scenes`]). An interrupt
//! still wakes a member at once: a tell, an attack on it, a nudge, a
//! come-to, or a gift, trade or attempt aimed at it.

use mud_world::pack::{EntityKind, Tier};
use mud_world::{Event, EventKind, RoomId, Seq, World};

use super::{Pending, Priority, RouteNote, Router, is_came_to, names};
use crate::scene::{MIN_SCENE_CAST, Scene, Turn, may_give_turn, next_turn};
use crate::turing::mix;

/// The reason of a wake the director gives.
pub const SCENE_TURN: &str = "scene turn";

/// Whether `ev` wakes `r` at once, scene or not.
fn interrupts(ev: &Event, r: &mud_world::EntityId) -> bool {
    match ev.kind {
        EventKind::Tell
        | EventKind::SelfControlNudge
        | EventKind::Combat
        | EventKind::GuardIntervene => true,
        EventKind::Give | EventKind::Trade | EventKind::Attempt | EventKind::Gear => ev.targets(r),
        _ => is_came_to(ev),
    }
}

impl Router {
    /// The open scene of `room`, for the observer and tests.
    #[must_use]
    pub fn scene(&self, room: &RoomId) -> Option<&Scene> {
        self.scenes.get(room)
    }

    /// The agent minds among `ev`'s recipients that a scene may hold: no
    /// human, no player character, no mob, online, not the actor.
    fn scene_cast(&self, ev: &Event, world: &World, room: &RoomId) -> Vec<mud_world::EntityId> {
        let mut cast: Vec<(u64, mud_world::EntityId)> = ev
            .recipients
            .iter()
            .filter(|r| !ev.is_by(r))
            .filter(|r| {
                world.entity(r).is_some_and(|e| {
                    !e.human
                        && e.online
                        && &e.room == room
                        && e.kind == EntityKind::Npc
                        && matches!(e.tier, Tier::Ambient | Tier::Persistent | Tier::Turing)
                })
            })
            .map(|r| {
                let h = mix(
                    self.cfg.seed,
                    &[
                        r.as_str().as_bytes(),
                        room.as_str().as_bytes(),
                        &ev.seq.0.to_le_bytes(),
                        b"scene",
                    ],
                );
                (h, r.clone())
            })
            .collect();
        cast.sort();
        cast.into_iter().map(|(_, r)| r).collect()
    }

    /// Opens a scene in `ev`'s room on a player's act, when none is open
    /// or the open one is spent. The members' waiting wakes from the room
    /// move into the scene. Returns what it dropped from a spent scene.
    pub(super) fn scene_open(&mut self, ev: &Event, world: &World) -> Vec<RouteNote> {
        let cfg = self.cfg.scene.clone();
        let Some(room) = ev.room.clone() else {
            return Vec::new();
        };
        if !cfg.enabled || !ev.player_actor || ev.is_body_line() {
            return Vec::new();
        }
        if self
            .scenes
            .get(&room)
            .is_some_and(|s| s.holder.is_some() || !s.spent(&cfg))
        {
            return Vec::new();
        }
        let mut notes = self.close_scene(&room, ev.seq, "scene: reopened by a player");
        let cast = self.scene_cast(ev, world, &room);
        if cast.len() < MIN_SCENE_CAST {
            return notes;
        }
        let mut scene = Scene::new(cast);
        for m in scene.cast.clone() {
            let pull = self.pending.get(&m).is_some_and(|p| {
                p.priority < Priority::Immediate
                    && p.forced.is_none()
                    && p.booked.is_empty()
                    && !p.macro_tick
            });
            if pull && let Some(p) = self.pending.remove(&m) {
                for s in p.seqs {
                    scene.hold(&m, s);
                }
            }
        }
        self.scenes.insert(room, scene);
        notes.retain(|n| matches!(n, RouteNote::Dropped { .. }));
        notes
    }

    /// Closes the scene of `room`, if one is open. What it still held is
    /// dropped: the members read it with `mud_events` when they next wake.
    fn close_scene(&mut self, room: &RoomId, seq: Seq, why: &str) -> Vec<RouteNote> {
        self.scenes.remove(room).map_or_else(Vec::new, |s| {
            s.held
                .into_keys()
                .map(|entity| RouteNote::Dropped {
                    entity,
                    seq,
                    why: why.to_owned(),
                })
                .collect()
        })
    }

    /// Holds `ev` for `r`'s turn, when a scene of `ev`'s room governs it.
    /// Returns the note, or `None` when the wake goes on as usual. A
    /// spent scene drops it: the members wait for a player to act.
    pub(super) fn scene_hold(&mut self, ev: &Event, r: &mud_world::EntityId) -> Option<RouteNote> {
        let room = ev.room.as_ref()?;
        let spent = {
            let scene = self.scenes.get(room)?;
            scene.member(r)?;
            if interrupts(ev, r) {
                return None;
            }
            scene.spent(&self.cfg.scene)
        };
        if spent {
            return Some(RouteNote::Dropped {
                entity: r.clone(),
                seq: ev.seq,
                why: "scene: spent until a player acts".into(),
            });
        }
        self.scenes.get_mut(room)?.hold(r, ev.seq);
        Some(RouteNote::Held {
            entity: r.clone(),
            seq: ev.seq,
            why: "scene: waits for its turn".into(),
        })
    }

    /// Notes a member named by `ev`'s speech or emote: it goes next.
    pub(super) fn scene_named(&mut self, ev: &Event, world: &World) {
        if !matches!(ev.kind, EventKind::Speech | EventKind::Emote) {
            return;
        }
        let Some(scene) = ev.room.as_ref().and_then(|r| self.scenes.get_mut(r)) else {
            return;
        };
        let text = ev.untrusted_text.as_deref().unwrap_or("");
        let named = scene.cast.iter().position(|m| {
            !ev.is_by(m)
                && world
                    .entity(m)
                    .is_some_and(|e| names(text, &e.name, &e.aliases))
        });
        if named.is_some() {
            scene.named = named;
        }
    }

    /// Steps every open scene at `now`:
    ///
    /// - a turn whose wake has not started within `turn_timeout_ms`
    ///   passes on;
    /// - a scene with no player left in its room closes, and the
    ///   anti-chatter counter governs the room again;
    /// - a scene with no turn out gives the next one ([`next_turn`]), if
    ///   [`may_give_turn`] allows it. A member that left, cannot act, or
    ///   has nothing new to read is passed over without a turn.
    ///
    /// Returns the routing decisions, for the observer.
    pub fn direct_scenes(&mut self, world: &World, now: u64) -> Vec<RouteNote> {
        let cfg = self.cfg.scene.clone();
        let rooms: Vec<RoomId> = self.scenes.keys().cloned().collect();
        let mut notes = Vec::new();
        for room in rooms {
            if !world.player_present(&room) {
                notes.extend(self.close_scene(&room, world.last_seq(), "scene: no player left"));
                continue;
            }
            let Some(scene) = self.scenes.get_mut(&room) else {
                continue;
            };
            if let Some(t) = scene.holder
                && !t.taken
                && now.saturating_sub(t.given_ms) >= cfg.turn_timeout_ms
            {
                scene.holder = None;
                scene.last = t.member;
            }
            if !may_give_turn(
                scene.holder.is_some(),
                true,
                scene.turns,
                cfg.max_turns,
                scene.spent,
                cfg.token_budget,
            ) {
                continue;
            }
            let n = scene.cast.len();
            let mut named = scene.named.take();
            let mut pick = None;
            for _ in 0..n {
                let k = next_turn(n, scene.last, named.take());
                let m = &scene.cast[k];
                let ready = world
                    .entity(m)
                    .is_some_and(|e| e.online && e.can_act() && e.room == room);
                if ready && scene.held.get(m).is_some_and(|h| !h.is_empty()) {
                    pick = Some(k);
                    break;
                }
                scene.last = k;
            }
            let Some(k) = pick else { continue };
            let member = scene.cast[k].clone();
            let mut seqs = scene.held.remove(&member).unwrap_or_default();
            scene.holder = Some(Turn {
                member: k,
                given_ms: now,
                taken: false,
            });
            scene.turns += 1;
            seqs.sort_unstable();
            let seq = seqs.last().copied().unwrap_or(Seq(0));
            let due = now + self.cfg.room_batch_ms[0];
            let p = self.pending.entry(member.clone()).or_insert_with(|| {
                Pending::new(Priority::RoomBatch, SCENE_TURN.to_owned(), now, due)
            });
            for s in seqs {
                if !p.seqs.contains(&s) {
                    p.seqs.push(s);
                    p.causes
                        .push((s, Priority::RoomBatch, SCENE_TURN.to_owned()));
                }
            }
            p.seqs.sort_unstable();
            if p.priority < Priority::RoomBatch {
                p.priority = Priority::RoomBatch;
                SCENE_TURN.clone_into(&mut p.reason);
            }
            p.due_ms = p.due_ms.min(due);
            notes.push(RouteNote::Queued {
                entity: member,
                priority: p.priority,
                seq,
                due_ms: p.due_ms,
            });
        }
        notes
    }

    /// Marks the turn of `entity` as started: its wake was taken.
    pub(super) fn scene_taken(&mut self, entity: &mud_world::EntityId) {
        for s in self.scenes.values_mut() {
            if let Some(t) = s.holder.as_mut()
                && s.cast.get(t.member) == Some(entity)
            {
                t.taken = true;
            }
        }
    }

    /// Ends the turn of `entity`, whose wake finished, and drops what it
    /// held up to `seen`: its wake already read that.
    pub(super) fn scene_finished(&mut self, entity: &mud_world::EntityId, seen: Seq) {
        for s in self.scenes.values_mut() {
            s.end_turn_of(entity);
            if let Some(h) = s.held.get_mut(entity) {
                h.retain(|q| *q > seen);
            }
        }
    }

    /// Charges `tokens` that `entity` spent to the scene whose turn it
    /// holds.
    pub fn scene_spend(&mut self, entity: &mud_world::EntityId, tokens: u64) {
        for s in self.scenes.values_mut() {
            if s.holder
                .is_some_and(|t| s.cast.get(t.member) == Some(entity))
            {
                s.spent = s.spent.saturating_add(tokens);
            }
        }
    }
}
