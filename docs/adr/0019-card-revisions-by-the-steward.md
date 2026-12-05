# ADR 0019: A mind revises its own card through the Steward

Status: proposed. It is accepted when the owner merges it.

## Context

ADR 0018 gives each persistent mind a card in `cast.toml`. On 2026-12-04
the owner decided that a mind may also revise its own card at run time,
through the Steward: its guard, then its council, with the owner's veto,
as for goals and refine overlays (ADR 0015, ADR 0016).

A card that never changes cannot follow play. A mind that lost its forge
should be able to fear that, weeks later. But a revision is text a model
wrote, and it goes into the mind's own instructions. So it takes the same
gates as other model text that reaches a prompt.

## Decision

- **A tool on the world server.** `mud_revise_card` takes one list
  (`voice`, `wants`, `fears`, `secrets` or `memories`), up to three lines
  to drop and add together, and a reason. Relationships are not a list a
  mind may revise: they name the cast, which only a pack's author changes.
  The tool sits on the internal `world` server, so a quiet tick may call
  it. It changes nothing at once.
- **A desk, then the row.** The supervisor queues a revision in memory,
  at most three per mind. Only a littleguy mind that the Steward keeps may
  queue one; any other answers `no_card`. Each Steward pass moves the
  queue into the mind's Steward row in `world.db`, at most six pending. A
  revision still queued at a restart is lost, and the tool's answer says
  that it waits on the Steward.
- **The guard.** Shape first: one to three lines, and the edit must apply
  to the card as it stands (a dropped line exists, an added line is new,
  the ADR 0018 bounds hold). Then text: each added line, and the reason,
  goes through the goal text guard with the card's line bound. Then
  repeat: a revision the council declined, or the owner rolled back, is
  declined again with no vote. The digest of a revision covers its list
  and its lines, never its reason.
- **The proved kernel, reused.** The decision is `vet::goal_verdict`, the
  proved goal kernel of ADR 0015. A revision has no check interval and no
  active slate (`active = 0`, `max_active = 1`). Its day cap is
  `max_card_accepts_per_day` (default 1, at most 24), and it expires after
  `proposal_ttl_hours`. So no new proof is needed. Card ballots share the
  day's ballot cap with goals and overlays.
- **The council.** Each member gets a fixed card system text, the mind's
  persona and private goal, the list as it stands, and the revision. The
  current lines, the revision's lines and its reason all go as
  `untrusted_text`. A majority accepts, as for goals.
- **Durable first.** An accepted revision is written to the Steward row
  before the persona changes. A failed write leaves it pending.
- **The persona follows.** `persona_prompt_with` renders the pack's card
  with every accepted revision over it, in order. A revision that no longer
  applies is skipped. The Steward sends the new persona to the daemon,
  which rewrites `lg.toml`, and a running daemon owes a `reload`. lg
  applies the `system` section from the next message. A daemon starts
  with the pack's persona, so after a restart the first pass sends the
  revised one. The pack's `cast.toml` never changes.
- **The owner's veto.** The observer lists each accepted and pending
  revision, escaped. Its "roll back card" button drops every accepted
  revision. Each dropped revision is vetoed and never accepted again. The
  persona returns to the pack's card at the next pass.
- **Off switch.** `card_revisions = false` under `[littleguy.steward]`
  closes the desk.

## An exception, in the manner of ADR 0016

An accepted line becomes persona text. Later ballots, of goals, overlays
and cards, send the persona as the character as it stands, not as
`untrusted_text`. That is model text in a trusted place. It is bounded by
the guard, a council majority, a small day cap and the owner's roll back.
The proposal itself, before it is accepted, is always `untrusted_text`.

## Consequences

- A mind can grow with play, and the owner can see and undo each change.
- Revisions live in the Steward row, so one world's mind never changes the
  card of another world (ADR 0018: a mind lives in one world).
- A bad revision costs one mind until the owner rolls it back. The day cap
  keeps that slow.
- Seed memories stay prompt text. A revision to `memories` changes that
  text, not lg's episodic memory (roadmap ask 19).
