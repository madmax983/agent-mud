# ADR 0022: A scene director gives turns

Status: proposed. It is accepted when the owner merges it.

## Context

Put a player in the Rusty Flagon with Marta, Vich and Torin, and have the
player say "Evening, all." Each NPC wakes on the line. All three answer at
once. Each answer then wakes the other two, and they answer each other.
The anti-chatter counter (ADR 0003) does not stop it. With a player in the
room an agent event never counts, by design: NPCs must not fall silent
around a player.

Group chats on character platforms solve this with a director. SillyTavern
picks one speaker at a time: a character named in the last line first,
then by talkativeness. The persistent-minds plan (phase P3, 2026-12-04)
asks for a scene object with turn order, a cap and a budget, wired into
the attention router. Its exit: a three-character scene in the Rusty
Flagon runs to its cap with no character speaking out of turn, and the
anti-chatter proofs still hold.

## Decision

- **A scene opens on a player's act.** When a player's event in a room
  reaches two or more agent-played NPCs that are online there, the router
  opens a scene for that room. The cast is those NPCs, in an order mixed
  from the world seed, the room and the event. Players are never cast,
  whoever plays them: a Turing PC still wakes as before. Each member's
  waiting non-urgent wake moves into the scene.
- **The scene holds its members' wakes.** While it is open, a wake that an
  event in the room would give a member waits in the scene instead
  (`RouteNote::Held`). An interrupt still wakes at once: a tell, a
  self-control nudge, an attack, a guard's intervention, a come-to, or a
  gift, trade, attempt or item use aimed at the member. The scene acts
  after the anti-chatter rule, and it never adds a wake that rule dropped.
- **The director gives one turn at a time.** Each supervisor step,
  `Router::direct_scenes` gives the next turn when `may_give_turn` allows
  it: no turn is out, a player stands in the room, fewer than `max_turns`
  turns were given, and the turns spent less than `token_budget` tokens
  (0: no limit). `next_turn` picks the member: the one named last in the
  room goes next, unless it just spoke; otherwise the turn goes round in
  cast order. A member that left, cannot act, or has nothing new is
  passed over without a turn. The turn's wake carries what the member
  missed, with reason `scene turn`. It ends when that wake ends. A turn
  whose wake has not started within `turn_timeout_ms` passes on.
- **The scene ends.** At its cap or budget the scene is spent. It drops
  its members' wakes until a player acts again, and that act opens a new
  scene. With no player left in the room the scene closes, and the
  anti-chatter counter governs the room again.
- **Config.** `[supervisor.scene]`: `enabled` (true), `max_turns` (6, 1 to
  64), `token_budget` (0), `turn_timeout_ms` (180000, 1 s to 1 h).
- **Proofs.** `formal/verus/src/scene.rs` mirrors `next_turn`,
  `may_give_turn` and `MIN_SCENE_CAST`. A director model folds any
  sequence of gives, ends and spends:
  - `lemma_turns_never_pass_the_cap`;
  - `lemma_the_holder_is_in_the_cast`;
  - `lemma_one_turn_at_a_time`: a give while a turn is out changes
    nothing;
  - `lemma_no_turn_without_a_player`: so the director never wakes an agent
    in a room the anti-chatter counter would count as agent-only, and
    the chatter proofs hold unchanged;
  - `lemma_no_turn_past_the_budget`;
  - `lemma_the_round_reaches_everyone`: with no names, every member gets a
    turn within `n` turns.

## Consequences

- A player's line in a crowded room gets one answer at a time, and the
  room settles after at most `max_turns` NPC turns per scene.
- A scene changes no state of the world. It lives in the router, so a
  restart forgets it. The next player act opens a new one.
- A booked wake (`mud_wake_me`) and an interrupt still wake a member
  outside its turn, and that mind may speak. A macro tick in the room
  already waits while a player acts there (`macro_defer_ms`).
- The plan's talkativeness order is left out: the cast has no such
  field. A pack field can add it later, as a tie-break after names.
