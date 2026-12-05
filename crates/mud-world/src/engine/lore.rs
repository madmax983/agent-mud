//! The lorebook in play (ADR 0020): who knows an entry, what a wake
//! carries, and who learns from speech.

use crate::ids::{EntityId, LoreId};
use crate::lore::{LoreDef, LoreView, MAX_LORE_CHARS, MAX_LORE_ENTRIES, lore_learns, lore_take};
use crate::pack::EntityKind;

use super::World;

impl World {
    /// Whether `entity` knows the entry `id` now: the pack gives it to
    /// everyone, names `entity`, or names the room it stands in, or
    /// `entity` learned it in play.
    #[must_use]
    pub fn knows_lore(&self, entity: &EntityId, id: &LoreId) -> bool {
        self.pack
            .lore
            .get(id)
            .is_some_and(|d| self.knows(entity, id, d))
    }

    fn knows(&self, entity: &EntityId, id: &LoreId, d: &LoreDef) -> bool {
        d.everyone
            || d.known_by.contains(entity)
            || self
                .state
                .lore_learned
                .get(id)
                .is_some_and(|s| s.contains(entity))
            || self
                .state
                .entities
                .get(entity)
                .is_some_and(|e| d.rooms.contains(&e.room))
    }

    /// The entries a wake of `entity` carries: those it knows that `texts`
    /// name by a key, in the pack's order, at most [`MAX_LORE_ENTRIES`]
    /// and [`MAX_LORE_CHARS`] characters. [`lore_take`] decides each one.
    #[must_use]
    pub fn lore_for(&self, entity: &EntityId, texts: &[&str]) -> Vec<LoreView> {
        if self.pack.lore.is_empty() {
            return Vec::new();
        }
        let text = texts.join("\n").to_lowercase();
        let (mut used, mut out) = (0_u32, Vec::new());
        for (id, d) in &self.pack.lore {
            let cost = d.cost();
            let known = self.knows(entity, id, d);
            if lore_take(
                known,
                known && d.named_in(&text),
                cost,
                used,
                out.len(),
                MAX_LORE_CHARS,
                MAX_LORE_ENTRIES,
            ) {
                used += cost;
                out.push(LoreView {
                    id: id.clone(),
                    text: d.text.clone(),
                });
            }
        }
        out
    }

    /// Teaches the entries `text` names to the entities in `speaker`'s
    /// room, by [`lore_learns`]: one line of `say`. Nothing is shown.
    pub(crate) fn spread_lore(&mut self, speaker: &EntityId, text: &str) {
        if self.pack.lore.is_empty() {
            return;
        }
        let Some(room) = self.state.entities.get(speaker).map(|e| e.room.clone()) else {
            return;
        };
        let text = text.to_lowercase();
        let hearers: Vec<(EntityId, bool, bool)> = self
            .present_in(&room)
            .filter(|e| &e.id != speaker)
            .map(|e| (e.id.clone(), e.room == room, e.kind == EntityKind::Mob))
            .collect();
        let mut learned = Vec::new();
        for (id, d) in &self.pack.lore {
            let speaker_knows = self.knows(speaker, id, d);
            let named = d.named_in(&text);
            for (h, same_room, mob) in &hearers {
                if lore_learns(speaker_knows, d.spreads, named, *same_room, *mob)
                    && !self.knows(h, id, d)
                {
                    learned.push((id.clone(), h.clone()));
                }
            }
        }
        for (id, h) in learned {
            self.state.lore_learned.entry(id).or_default().insert(h);
        }
    }
}
