# Roadmap

Planned work that a decision already shapes. Nothing here is built yet,
apart from the upstream asks marked done.

Runtime persistence (ADR 0011) is built, all four phases: the versioned
store, its side rows and turns, events retention with an archive; persisted
bookings, the macro schedule and count, wake ids that never repeat, plans
that resume at their cursor; budgets that survive a restart; and the boot
derivations (Immediate-only replay of addressed events, the chatter fold
over the event log, MCP cursors from each agent's replay floor). What
follows builds on it.

## Admin rollback

Restore `world.db` to a point, then replay the events archive.

- **Why it is possible.** Retention never deletes history outright: every
  trimmed event is first appended, in seq order, to
  `<archive_dir>/events-YYYY-MM-<epoch>.jsonl` and synced (ADR 0011). The
  epoch names the `world.db` the events came from. With a backup
  of `world.db` (the snapshot, the ledger and the side rows at a point) and
  the archive, an operator has every event since that point, in order,
  whether it is still in the table or not.
- **What it would do.**
  1. Stop the server; keep the current `world.db` aside.
  2. Restore a backup of `world.db` taken at seq `S`.
  3. Read the archive and the kept file's `events` table for every event
     after `S` up to a chosen seq `T`, oldest first.
  4. Replay: events are outcomes, not commands, so a replay re-applies the
     state changes each event records (or re-runs the commands that caused
     them through `World::execute` with the dice of the snapshot, where the
     event names its actor's line), and checks each step's seq and
     resulting events against the archive. A divergence stops the replay
     at the last matching seq.
  5. Mint a new epoch for the restored file, so no wake id repeats and
     its events after `S`, which reuse seqs the archive already holds
     under the old epoch, go to new archive files. Without a new epoch,
     retention refuses to trim at the first reused seq whose line differs
     (ADR 0011); it never deletes such an event unarchived.
- **Agents' plans do not roll back.** lg's goals (and, with refine, its
  overlays) live in each daemon's own `lg.db`; the Steward's row in
  `world.db` would roll back with the world while lg keeps what it
  decided. The Steward settles from lg's listings, so it follows lg, but
  a rolled-back world meets agents with goals from its future.
- **Open questions.** Events would need the command line (or enough of the
  state change) to replay deterministically; today they carry the
  outcome, its recipients and the actor. The ledger (`mints`) must roll
  back with the world. Agents' own memories (`lg.db`, `harvest.db`) do not
  roll back; they would remember a future that did not happen.
- **Tooling.** A `mud rollback --to-seq T` command beside `mud check`,
  read-only until `--apply`, that reports how far the archive covers and
  where a replay would diverge.

## Card revisions by the Steward

Built in [ADR 0019](adr/0019-card-revisions-by-the-steward.md). A mind
asks with `mud_revise_card`; the Steward guards it, decides it with the
goal kernel and its council, writes it to the row, and sends the revised
persona to the daemon. The observer shows each revision and rolls a mind
back to its pack card.

## A lorebook known by who heard it

Built in [ADR 0020](adr/0020-a-lorebook-known-by-who-heard-it.md). A pack's
`lore.toml` gives each entry keys, a text and who knows it. A wake carries
what its character knows and hears named, and a `say` teaches it to the
room. Still open: regions and factions as scopes, a `tell` that spreads
lore, and a told entry linked to its memory episode (ask 19).

## Ties are facts the server keeps

Built in [ADR 0021](adr/0021-ties-are-facts-the-server-keeps.md). The
world records who met whom, debts and oaths, and each wake shows a
character its own ties. Still open: an `employer` tie for a pack that
pays wages, collecting a debt, and a reputation for a broken oath.

## A scene director gives turns

Built in [ADR 0022](adr/0022-a-scene-director-gives-turns.md). With a
player and two or more NPC minds in a room, the router opens a scene: one
NPC speaks at a time, a name said in the room goes next, and the scene
ends at its cap or token budget. Still open: a talkativeness field as a
tie-break, and a scene that outlives a restart.

## Minds hosted on zerg

Built in [ADR 0023](adr/0023-minds-hosted-on-zerg.md). `[zerg]` hosts a
tier, or a list of entities, as zerg agents on Sprites; local and hosted
minds share one world. It needs zerg's app routes and `--forward-agent`
(zerg milestone Z15). Still open: a toolset name per app, so one zerg
serves two worlds, and the spend of a hosted heartbeat.

## The player layer

Built in [ADR 0024](adr/0024-the-player-layer.md). A player sets a
`persona`, and `ooc` gives help, a recap, the narrator's answers and a
mind's memories of the player, read with lg's `recall` (littleguy
M5.16). The observer shows the same memories. Still open: a nickname
list per player for the memory filter, and a recap across a restart.

## Story arcs with a DM

Built in [ADR 0025](adr/0025-story-arcs-with-a-dm.md). A pack's
`arcs.toml` holds arcs whose beats fire in order once players have done
what each waits for. The world checks every beat. A DM model only says
when a due beat lands and adds a note to each cued character. The crypt
pack's arc runs over two days. Still open: branching beats, and a DM
that runs on littleguy with its own memory.

## Upstream littleguy asks

The autonomy work (ADR 0015, ADR 0016) asks littleguy for these, as
issues and PRs, never as patches. Each is worked around here until it
lands.

- **Done: an expected pointer on `overlay_activate` (ask 13).** littleguy
  #122 (`c507731`): `overlays` answers `head`, and
  `overlay_activate` takes `expected: {"active", "head"}`, checked in the
  store's swap. The Steward sends it on every activate, so a human move
  between its read and its activate is refused (`overlay_moved`), not
  undone after the fact. The phase 4 `previous` check stays only for an
  older lg, which answers without `guarded`.
- **Done: the head of a move in `overlay_active`.** littleguy #124
  (`6678a9b`, the commit CI pins) names the `head` of the move each
  `overlay_active` reports. The Steward stores it as the head of its own
  move and compares it each pass, so a person who moves the pointer away
  and back between two passes is seen as a veto (ADR 0015, amended
  2026-11-27). An lg at #122 still works: its answer names no head, and
  the Steward takes the head that the guard of its move implies.
- **Open: the activation log on the socket (ask 14).** The head says that
  the pointer moved after a read, which settles a lost answer when lg
  shows the read pointer (not applied) or the read version with a new
  head (a move away and back, a veto). It does not say who moved it. When
  lg shows the activate's own version, the Steward's move and a human's
  move to that version look the same, so the Steward still fails safe
  (undo a text and pause; take a `{}` off a text as a Roll back). It
  needs each move's `from`, `to`, `seq` and author on the socket: the
  head of #124 comes only in an answer that arrives, so a lost answer
  stays as it was.
- **Open: dropping a queued activate whose client is gone (ask 15).** It
  would end the late list.
- **Open: a version and features answer before the config (ask 18).**
  `lg --version` prints `lg 0.1.0` for every build, and there is no
  `features` request (ask 10), so the MUD cannot ask an `lg` what it reads
  before it writes an `lg.toml`. An `lg` built before littleguy #108
  exited at start on `[compaction]`, and every wake of its agent failed.
  The MUD now reads lg's `unknown field` message from `lg.log`, leaves an
  optional part out (`compaction`, `max_request_bytes`) and warns, and
  fails with the minimum commit for any other part (`mud_supervisor::littleguy::compat`). The ask: `lg
  --version` with the commit and the cargo features of the build, or an
  `lg features` command that lists the config sections and keys the
  build reads. Then the MUD checks before it writes a config, and drops
  the log parse.
- **Open: seed memories as episodes (ask 19).** A card's `memories`
  (ADR 0018) are prompt text today. The ask: an owner request that writes
  an episode into an agent's memory graph, with an idempotency key, so the
  supervisor seeds them once at a mind's first start and the prompt drops
  them.
- **Open:** a ledger row for the proposer (ask 1), `[refine] parts` (2),
  a guardrails ceiling (3), provenance of a web move (4), idempotency keys
  (5), a loop probe (6), goal fields (7), a decide reason (8), tick pause
  (9), a `features` request (10), an owner event stream (11),
  host-delivered wakes (12), and the tool and memory switches (16, 17).

## Deferred until a need is shown

- A wake journal.
- `mud vacuum` (an offline `VACUUM` of `world.db`).
- Skipping quiet ticks by hash.
- Persisting the Turing AFK spell.
