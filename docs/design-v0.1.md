# littleguy MUD — Design Document (v0.1)

This is the design this repository implements. Where the build made a
decision the design left open, the ADRs in `docs/adr/` record it.

## 1. Core thesis and invariants

A text-native, room-based MUD where humans and littleguy agents share the
exact same world and command surface. Persistent NPCs inhabit the world
with private memory and goals, while one or two hidden agent PCs serve as
an informal Turing experiment.

**Hard invariants**

- **The server owns physics.** Rooms, exits, HP/FP, inventory, currency
  and combat resolution live in the MUD server. Neither humans nor agents
  can narrate state into existence: every state mutation goes through the
  same deterministic verb parser.
- **Information is strictly local.** No global hive mind. An agent
  observes only events in its current room (plus direct tells and boards
  it physically reads). Rumors propagate only when an entity walks to
  another room and repeats them.
- **Zero tokens in empty rooms.** Agents do not free-spin on fast ticks
  when no player is nearby. A player is any player character, a human's or
  an agent-played PC's: NPCs react to both alike, or the difference would
  give the agent PC away. Ambient world motion runs on infrequent
  macro-ticks; real-time conversation wakes are event-driven.
- **Untrusted speech is data, never instruction.** All player- and
  agent-authored text (say, emote, tell, board post) is quarantined inside
  an `untrusted_text` envelope. Server-side rules enforce permissions (a
  shopkeeper cannot give stocked merchandise without a completed sale,
  whatever the LLM asks, and nobody takes stock out of a shop fixture).
- **Setting-agnostic engine.** The Rust core knows nothing about swords,
  goblins or silver. Fantasy is just the first data-driven world pack
  (`worlds/crypt-v01/`).

## 2. Topology: the Mercer pattern

The MUD server owns the world and lifecycle; littleguy owns the minds.

Since v0.2, humans log in with a password; accounts live outside the world, in `accounts.db` (ADR 0009).

```mermaid
flowchart TB
  H[Human clients: web / telnet] -->|same command protocol| S
  A[littleguy agents: NPCs and Turing PCs] -->|MCP| S
  subgraph S[MUD server]
    R[mud-rules: 3d6 core, self-control]
    W[mud-world: rooms, store, verb parser]
    M[mud-mcp: scoped MCP look/events/sheet/command]
    V[mud-supervisor: processes, attention router, budgets]
  end
  S --> D[Durable agents: littleguy on harvest + SQLite<br/>merchants, faction leaders, Turing PCs]
  S --> E[Light NPCs: autumn-plugin-agent<br/>guards, drunks, mobs]
```

- **Control plane** (`mud-supervisor` → littleguy): the daemon provisions
  and supervises each persistent agent with its own SQLite database,
  generated `lg.toml` and per-entity MCP token. It owns online/offline
  schedules and pushes event-driven wakes.
- **Interaction plane** (littleguy → `mud-mcp`): from inside littleguy the
  world is a narrow MCP server. Agents do not know they are supervised,
  and any MCP-capable client can drop into a character slot.
- **The heartbeat catch.** littleguy refuses non-internal MCP calls on
  unattended heartbeat ticks, so the supervisor drives agents through the
  chat surface (room-event batches as incoming messages) and keeps
  littleguy's heartbeat for quiet reflection and memory consolidation.

## 3. Agent tiers and wake policy

| Tier | Runtime | Wake trigger | Memory |
|---|---|---|---|
| Ambient NPCs (guards, townsfolk) | autumn-plugin-agent | a human enters or speaks; 10–30 s cooldown | rolling transcript + persona card |
| Persistent inhabitants (merchants, barkeep, fence) | littleguy (harvest + SQLite) | human interaction + slow macro-tick (2–6 h) | private memory, notes, goals |
| Turing PCs (1–2 hidden accounts) | littleguy (harvest + SQLite) | room events through a selective-attention filter + session schedule | private memory, goals, grudges |

**Attention router**

| Priority | Triggers | Debounce | Behavior |
|---|---|---|---|
| Immediate | attack on the entity, a tell, a self-control nudge, speech naming it | 0–500 ms | wakes at once, bypasses AFK |
| RoomBatch | player say/emote/enter/leave/drop in the room | 2–4 s rolling | one wake per burst |
| Ambient | NPC activity while a player is present | 5–10 s + cooldown | selective attention, cooldown |
| MacroTick | timer, 2–6 h ± 20% | none | unless another player acted in the room within `macro_defer_ms` (10 min); an idle player does not hold it back, and a tick lost to an unavailable mind retries in minutes (ADR 0003) |

**Anti-chatter.** Each room tracks `agent_only_turns` and
`player_present`. A player event (human or agent PC) or a macro-tick
resets the count; each NPC event with no player present increments it; at
`MAX_AGENT_ONLY_TURNS` (2) the router drops cross-agent wakes in that room
until reset. The engine's own line about a body (a collapse, a stagger, a
death, a respawn) is the world's: it neither counts nor resets, whoever's
body it is (the proved `chatter_input_for`, ADR 0014).

**A wake ends when its mind does (ADR 0014).** An entity stays busy until
its mind has really finished (a littleguy op read after a timeout), so no
second chat starts while an op is live. A wake's bound
(`[supervisor] wake_timeout_ms`, 120 s, or per tier in
`wake_timeout_ms_by_tier`) counts only the time outside the gate's typing
holds (the proved `wake_expired`), so a hidden PC typing a long notice is
not cut off. When the mind settles having answered, its next wake drops
the events it already read with `mud_events`; a wake that failed or
ended with no answer still owes them. Combat that interrupts a held line wakes
the PC only if no wake of it is running. Spend that comes in after a
wake's line has its own feed line (`late`).

**Out cold, no wakes (ADR 0012).** While an agent is unconscious or dead
the router holds its wake: events, due bookings and macro-ticks wait with
it (the proved `wake_admit` kernel: nothing is delivered while it cannot
act, nothing held is lost). When it comes to, one Immediate "came to" wake
carries all of it. Each wake message has a `you:` block (HP, FP, wound
state, unconscious) cut from the agent's own sheet.

**Budget breakers.** Soft cap (80% of the daily budget): double cooldowns,
no ambient wakes. Hard cap (100%): deterministic fallback until UTC
midnight, with canned flavor ("Torin grunts and keeps hammering."). The
day's spend lives in `world.db` (ADR 0011): what the supervisor metered and
what littleguy's ledger reported, stored with every wake's close and
restored at boot, with each littleguy meter primed from its ledger, so a
restart keeps the breaker where it was.

**The autonomy loop (ADR 0015).** A littleguy agent plans for itself
between wakes: a heartbeat tick is a quiet moment that may read, keep
notes, research ideas, propose a goal and book a wake, never act in the
world. The Steward, the supervisor as each daemon's owner on its socket,
decides each proposed goal: a text guard with no model call, the proved
`goal_verdict` (caps on active goals and daily accepts, a TTL on every
wait), then a strict majority of a tool-less council on a `[models]`
alias. Each decision is written to `world.db` as an intent before `decide`
is sent, shown on the observer and noted in the agent's next wake. An
accepted goal is pursued on a macro tick or a booked wake, whose message
lists it as data. At the hard budget cap the daemon goes quiet (no
heartbeat, no memory), and lg's own goals page stays the veto. With
`[littleguy] refine` (the default is `menu`), the Steward also runs lg's
refine proposer now and then, lets the council pick operator menu items
from it as evidence, and activates them itself one move above an empty
baseline, checking lg's pointer before and after each move; while a
text runs, one press of lg's Roll back button returns to the baseline and
pauses refine for that agent (the observer says what a Roll back would
do).

## 4. Turing PCs

Friction, not prose: session windows shifted by a daily offset (±20
min); a 35% selective-attention filter (100% on goal keywords); 2–6 min
distracted spells while idle in town; a typing-delay buffer
(`reaction 800..2200 + (chars/5)/(wpm/60) s × jitter 0.85..1.15`, moves
and combat 600..1400 ms; combat cancels a buffered line and re-wakes,
unless a wake of the PC is still running; typing time never counts toward
a wake's timeout);
selfish concrete goals and a terse lowercase style; blind testing (never
announce how many are online).

## 5. Rules engine (`mud-rules`)

One mechanic, `3d6 <= effective skill + modifiers`, for combat, stealth,
lockpicking, haggling and social checks; all randomness through
`DiceRng`. ST/DX/IQ/HT (default 10); HP from ST and FP from HT; wound
states (below 1/3 HP staggered with Dodge halved; at 0 reeling with HT
rolls to stay conscious; at −HP dying). Recovery (ADR 0012, pack
`[recovery]`): 1 HP per step (a minute) for everyone in the world; an
unconscious entity comes to above 0 HP, or on a successful come-to roll
(crypt-v01: HT) each step while above −HP, and the room sees it stir.
Death (pack `[death]`): the dead wake at the respawn room with a share of
their HP (crypt-v01: a third) and drop their purse where they fell; mobs
respawn on their own timer, with the kit their cast entry lists made new
and ledgered, while the old kit stays where it fell as loot (ADR 0012,
`[cast.x] respawn_kit`, unset means yes). Leaving a fight (ADR 0013, pack `[combat]`):
with a hostile in the room every way out needs `flee` (DX; each hostile
strikes on a failure), except that with `retreat_free` (crypt-v01) the
way you came in is a normal walk; a bare `flee` runs back the way you
came when no hostile waits there, else to a room with no hostile, else
back the way you came. A turn in a fight (ADR 0017, pack `[combat]`):
`attack` and `defend` draw a round in which each hostile strikes once,
and with `use_draws_strike` (crypt-v01) so does a `use` that acts (a
heal, a pouch, a key, a scripted use), after the item works. A heal on
someone unhurt is refused and keeps the item. A use that kills its user
ends the turn: no hostile strikes the body where it wakes. With
`foe_memory_minutes` (crypt-v01: 5) a hostile remembers a body it fought
for that long, and sees it walk back in hidden: it enters as if not
hidden and draws the strike on entering. Mobs strike only a body that
still acts. Attack → Dodge/Parry/Block (bypassed on a
critical) → `(raw − DR).max(0) × multiplier` (crushing and
burn ×1, cutting ×1.5, impaling ×2). Traits with self-control numbers
(greedy 12, cowardly 12, impatient 12) roll when a trigger reaches the
room; a failure sends a private `self_control_nudge`.

## 6. Command surface and MCP

Perception and movement: `look`, `exits`, `examine`, `move`, `inventory`,
`sheet`. Social: `say`, `emote`, `tell`, `board read|post`. Economy and
items: `take`, `drop`, `give`, `buy`, `sell`, `equip`, `use`. Ties
(ADR 0021): `lend`, `repay`, `forgive`, `swear`, `release`. Action and
combat: `attack`, `defend`, `flee`, `attempt <skill> [on <target>]`.

MCP tools: `mud_look`, `mud_sheet`, `mud_events(since_seq)` (with
quarantined `untrusted_text` and private nudges, and `truncated: true`
when `since_seq` is older than the in-memory log of the last 10000
events) and `mud_command(cmd)` (a deterministic resolution object or a
structured `error_code` such as `POLICY_TRADE_REQUIRED`).

Persistence (ADR 0011): `world.db` carries a schema version, an epoch and a
boot number; supervisor state (bookings, macro counters, plans, spend)
lives in its side tables and commits with the world command that consumed
it; old events are archived to `archive/events-YYYY-MM-<epoch>.jsonl`
before they are trimmed. After a restart, bookings, the macro schedule and
the scripted rule counters come back, and a scripted plan resumes at its
cursor (an errand after any outage, a reactive plan within 120 s), so each
of its effectful lines takes effect once: torin posts one BOUNTY however
the server dies. What changes at event rate is derived at boot from the
reloaded log: a tell, an attack or a mention by name that no committed
wake of its agent consumed, at most 120 s old, is replayed once as an
Immediate wake; the anti-chatter counters are folded from the log; each
agent's MCP cursor starts at the last event its committed wakes consumed.

## 7. Starter world: `worlds/crypt-v01/`

Town (safe; guards intervene): Notice Board and Market, Smithy, Town
Square, Rusty Flagon, Dark Alley, Fence's Backroom. Cellar and crypt
(dark, −3 without a light): Cellar Landing, Root Cellar, Wine Vault, Rat
Warren, Flooded Cistern, Ossuary Crypt, Collapsed Drift. The alley grate
is locked (lockpicking −2 or the key) and locks itself again 30 minutes
after it is opened. Two rat pups in the root cellar (the way in for a new
player), giant rats in the vault and warren, a rusted lockbox in the
cistern, a skeletal warden and a dwarven iron-ore cache in the ossuary.
Rubble chokes the ossuary's dwarf stair: no pick opens it
(`pickable = false` on the lock), and `clear` opens it while the warden
is down, for an hour. Below it, a cave crawler guards a seam of
ore.

What the pack's scripts add (docs/scripting.md walks through each):

- `search` the fallen: each death of a mob pays its first good searcher
  one roll on the mob's loot table, from a per-day pool.
- Liar's bones at the Flagon: `bones` and `call`; bids are `say`, stakes
  are `give`, and Marta can hold the pot. A cup down stays as it fell
  until the call, and the call ends the round for every cup of it.
- The rumor of the day: the day picks a cache's room and spot.
  `eavesdrop` at the Flagon hints at the room, `case` in Vich's backroom
  at the spot, and the first `dig` in the right place pays.
- The dwarf drift: `mine` with a miner's pick (Torin sells three) gives
  each miner a chunk a day, four a day in all. Torin pays 15s a chunk.
  His shop's `buy_pool`, the town's `ore_bounty` of 60s a day, pays for
  four chunks a day, as many as the seam yields, and he smelts them. His
  own purse pays only past that. So ore comes back each day, and his bounty keeps its
  worth however long the world runs. Torin also sells a hatchet, the
  cheap step between the dagger and a sword.

Shops (ADR 0013): Marta's stock sits on the shelf behind the bar, Torin's
on the weapon rack, Vich's in his crate of oddments. A shop sells while
its keeper can act in its room (`unattended = true` makes an honesty
box), so a keeper who goes below leaves the stock at home. Each keeper,
and Hale, has a soft post: away from it, the macro-tick cue gives the way
back. Torin wields a broadsword and wears a jerkin; every player starts
with a lit torch.

Balance: a test holds it (`crates/mud-world/src/engine/balance_tests.rs`).
It plays seeded duels through `World::execute`. The targets, for a fresh
world:

- A fresh player beats one giant rat 70-80% of the time, wounded (half HP
  or less) on 35-65% of the wins.
- Both rats in one run with no heal: 35-50%. A bandage between them adds
  5 points or more, a draught 10 or more, and a draught 2 more than a
  bandage.
- A fresh player beats the skeletal warden under 10% of the time alone.
  With a shortsword and a leather jerkin, one, two and three players win
  20-35%, 60-75% and 85% or more.
- A broadsword (the template has broadsword-10) beats a shortsword by a
  point or more at each party size.
- A respawned warden fights the same as the first: it comes back at full
  HP with a new blade (ADR 0012).
- The warden's grave-blade is a poor weapon in a player's hand: the
  starting dagger beats it by 10 points or more against a rat. Its value
  is 0, so no keeper buys it, and farming the warden empties no purse.
  It is Hale's proof for the bounty, and he keeps each blade he pays
  for, so each blade pays once.
- A fresh player beats both root-cellar pups in one fight 85-95% of the
  time, 10 points more often than one giant rat, and dies of it 2% of
  the time or less (no death in 2000 seeds).
- A fresh player beats the drift's cave crawler 45-60% of the time, and
  85% or more with a shortsword and a jerkin. Against its chitin (DR 1) a
  hatchet beats the dagger by 8 points or more, and the sword beats the
  hatchet by 20 or more. Against the warden's bone (DR 2) one player with
  a hatchet beats one with the dagger by 8 points or more (about 12% to
  2%). Against a rat the hatchet stays within 8 points of the dagger
  (about 72% to 77%).

The fast test, `crypt_v01_holds_its_balance`, plays 400 seeds per row and
checks wider bands, the pups' death share, that each heal works, and the
orderings and the close pair with a looser margin (the broadsword rows
summed over the party sizes). The ignored `balance_table` test plays 2000
seeds per row, prints the full table and a `MISS` line for each target it
misses; `BAL_PACK` points it at an edited copy of a pack.

These targets hold for a world made under this pack. A saved world keeps
the attrs and skills its cast and players had when it was saved:
reconcile copies a cast entry's new starting gear and `respawn_minutes`
into a saved world, but not its attrs or skills, and a player keeps the
skills the template gave at creation. Item damage is read from the pack
at each strike. So a world saved before the balance step keeps
brawling-12 rats and a broadsword-12, HT-12 warden, and its players have
no broadsword skill; there a fresh player beats one rat about 60% of the
time, the no-heal run about 15%, three shortswords beat the warden about
half the time, and three broadswords almost never. The "saved" rows of
the balance test measure that world. To get the balance, start a fresh
world (a new database). A later engine step may refresh cast stats at
load.

A saved world does pick up the first content pack's rooms, mobs, locks,
verbs and pools: reconcile adds a room or a cast entry that the save
lacks. It does not add new stock to a shop that it already has, so a
saved Torin has no hatchet or miner's pick on his rack. In that world a
pick turns up only as rare loot on the crawler (at most one a day), and
players made before keep no Axe/Mace skill.

Since v0.2 the pack also ships Rhai world scripts (`scripts.toml`,
`scripts/`): `pray` in the ossuary, `listen` in the alley and on the
cellar stair, the fence's curtain, the warden's blade over the ore, the
bone charm, and Hale's mind. See [docs/scripting.md](scripting.md) and ADR
0010.

| Entity | Role and tier | ST/DX/IQ/HT | Key skills | Traits | Seeded goal |
|---|---|---|---|---|---|
| marta | barkeep, persistent | 10/10/12/11 | fast_talk-13, detect_lies-12, merchant-11 | gossip(12), pacifist_self_defense | track who enters the cellar; eavesdrop daily and sell the cache's room; run liar's bones |
| torin | blacksmith, persistent | 13/11/10/12 | smith-14, merchant-12, broadsword-11 | stubborn(12), honest(12) | out of ore; 15s a chunk; posts a bounty on macro-tick 1; sells picks and hatchets for the drift |
| vich | alley fence, persistent | 9/12/12/10 | stealth-13, lockpicking-13, streetwise-13 | greedy(12), cowardly(12) | buys loot at 60%; sells the grate key for 20s; cases the cache's spot daily |
| guard_01 (Hale) | square guard, ambient | 12/11/9/11 | spear-12, intimidate-11, observation-10 | duty(12), blunt | keep the peace; warn people off the alley |
| kestrel | hidden Turing PC | 10/12/11/11 | shortsword-13, lockpicking-12, stealth-12, merchant-10 | curious(12), impatient(12) | 40s for a lantern and jerkin; recruit a human; never split under 50/50 |

## 8. Layout and v0.1 done criteria

Crates `mud-rules`, `mud-world`, `mud-mcp`, `mud-supervisor`,
`mud-server`; the pack `worlds/crypt-v01/`.

Done when:

1. A headless smoke test passes: torin posts the ore bounty on
   macro-tick 1, kestrel reads the board, and kestrel tries to recruit a
   human entering the Rusty Flagon.
2. Humans connect through the autumn-web terminal and interact with marta,
   torin, vich, guard_01 and kestrel.
3. A private observer dashboard shows live agent goals, wake triggers,
   self-control rolls and daily token burn.
