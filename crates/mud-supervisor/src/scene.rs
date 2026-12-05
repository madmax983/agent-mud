//! The scene director (ADR 0022): when a player's act reaches two or more
//! agent minds in one room, they take turns, one at a time, up to a cap.
//!
//! Without a director every NPC in the room wakes on the player's line,
//! and they answer at once and then answer each other. The anti-chatter
//! counter does not stop that: with a player in the room, agent events
//! never count. A scene holds each member's wakes from the room until its
//! turn, gives the turn to one member at a time, and ends at its cap or
//! its token budget. The kernels are proved in `formal/verus/src/scene.rs`.

use std::collections::BTreeMap;

use mud_world::ids::{EntityId, Seq};
use serde::{Deserialize, Serialize};

// mirror-begin scene_consts
/// The fewest agent minds a player's act must reach to open a scene.
pub const MIN_SCENE_CAST: usize = 2;
// mirror-end scene_consts

// mirror-begin next_turn
/// Whose turn is next of `n` cast members, after `last` (`n` or more
/// before anyone has spoken). A member `named` in the scene goes first,
/// unless it just spoke. Otherwise the turn goes round in cast order.
#[must_use]
pub const fn next_turn(n: usize, last: usize, named: Option<usize>) -> usize {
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
) -> bool {
    !out && player_here && turns < cap && (budget == 0 || spent < budget)
}
// mirror-end may_give_turn

/// `[supervisor.scene]`: the director's knobs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SceneConfig {
    /// Whether a player's act opens scenes at all.
    pub enabled: bool,
    /// The most turns one scene gives (1 to 64).
    pub max_turns: u32,
    /// The most tokens the turns of one scene may spend; 0 is no limit.
    pub token_budget: u64,
    /// A turn whose wake has not started within this many ms passes on.
    pub turn_timeout_ms: u64,
}

impl Default for SceneConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_turns: 6,
            token_budget: 0,
            turn_timeout_ms: 180_000,
        }
    }
}

/// The turn that is out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    /// The member, by its place in the cast.
    pub member: usize,
    /// When the director gave it.
    pub given_ms: u64,
    /// Whether the member's wake has started.
    pub taken: bool,
}

/// One open scene: the agent minds of one room, taking turns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scene {
    /// The members, in turn order.
    pub cast: Vec<EntityId>,
    /// The member that spoke last; `cast.len()` before anyone has.
    pub last: usize,
    /// The turn that is out.
    pub holder: Option<Turn>,
    /// The turns given so far.
    pub turns: u32,
    /// The tokens the turns spent so far.
    pub spent: u64,
    /// The member named last in the room, who goes next.
    pub named: Option<usize>,
    /// What each member has not seen yet, for its turn.
    pub held: BTreeMap<EntityId, Vec<Seq>>,
}

impl Scene {
    /// A scene of `cast`, in that turn order, that no one has spoken in.
    #[must_use]
    pub const fn new(cast: Vec<EntityId>) -> Self {
        Self {
            last: cast.len(),
            cast,
            holder: None,
            turns: 0,
            spent: 0,
            named: None,
            held: BTreeMap::new(),
        }
    }

    /// Whether the scene can give no more turns until a player reopens it.
    #[must_use]
    pub const fn spent(&self, cfg: &SceneConfig) -> bool {
        !may_give_turn(
            false,
            true,
            self.turns,
            cfg.max_turns,
            self.spent,
            cfg.token_budget,
        )
    }

    /// The place of `entity` in the cast.
    #[must_use]
    pub fn member(&self, entity: &EntityId) -> Option<usize> {
        self.cast.iter().position(|c| c == entity)
    }

    /// Holds `seq` for `entity`'s turn.
    pub fn hold(&mut self, entity: &EntityId, seq: Seq) {
        let held = self.held.entry(entity.clone()).or_default();
        if !held.contains(&seq) {
            held.push(seq);
        }
    }

    /// Ends the turn out, if `entity` holds it and its wake started.
    /// Returns whether it ended.
    pub fn end_turn_of(&mut self, entity: &EntityId) -> bool {
        match self.holder {
            Some(t) if t.taken && self.cast.get(t.member) == Some(entity) => {
                self.holder = None;
                self.last = t.member;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_named_member_goes_next_unless_it_just_spoke() {
        assert_eq!(next_turn(3, 3, None), 0, "the first turn");
        assert_eq!(next_turn(3, 0, None), 1);
        assert_eq!(next_turn(3, 2, None), 0, "the turn wraps");
        assert_eq!(next_turn(3, 0, Some(2)), 2, "named first");
        assert_eq!(next_turn(3, 2, Some(2)), 0, "no monologue");
        assert_eq!(next_turn(3, 0, Some(7)), 1, "a stale name is ignored");
        assert_eq!(next_turn(0, 0, None), 0);
    }

    #[test]
    fn a_turn_needs_a_player_room_under_the_cap_and_budget() {
        assert!(may_give_turn(false, true, 0, 6, 0, 0));
        assert!(!may_give_turn(true, true, 0, 6, 0, 0), "one at a time");
        assert!(!may_give_turn(false, false, 0, 6, 0, 0), "no player");
        assert!(!may_give_turn(false, true, 6, 6, 0, 0), "the cap");
        assert!(!may_give_turn(false, true, 0, 6, 500, 500), "the budget");
        assert!(may_give_turn(false, true, 0, 6, u64::MAX, 0), "no limit");
    }

    #[test]
    fn a_turn_ends_only_for_its_holder_once_taken() {
        let mut s = Scene::new(vec![EntityId::from("a"), EntityId::from("b")]);
        s.holder = Some(Turn {
            member: 1,
            given_ms: 0,
            taken: false,
        });
        assert!(!s.end_turn_of(&EntityId::from("b")), "not started yet");
        s.holder = s.holder.map(|t| Turn { taken: true, ..t });
        assert!(!s.end_turn_of(&EntityId::from("a")));
        assert!(s.end_turn_of(&EntityId::from("b")));
        assert_eq!((s.holder, s.last), (None, 1));
    }

    proptest! {
        #[test]
        fn the_turn_stays_in_the_cast_and_moves_on(
            n in 1usize..12, last in 0usize..13, named in proptest::option::of(0usize..13)
        ) {
            let r = next_turn(n, last, named);
            prop_assert!(r < n);
            if n >= 2 && last < n {
                prop_assert_ne!(r, last);
            }
        }

        #[test]
        fn a_round_reaches_every_member(n in 1usize..12, start in 0usize..12) {
            let mut seen = vec![false; n];
            let mut last = start % n;
            for _ in 0..n {
                last = next_turn(n, last, None);
                seen[last] = true;
            }
            prop_assert!(seen.iter().all(|s| *s));
        }
    }
}
