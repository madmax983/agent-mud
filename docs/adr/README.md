# Architecture decision records

ADRs are numbered in merge order; design docs say "the accounts ADR", not a
number, and the number is assigned when the ADR merges.

| ADR | Decision |
|---|---|
| [0001](0001-the-server-owns-physics.md) | The server owns physics; minds only type commands |
| [0002](0002-the-supervisor-owns-lifecycle.md) | The supervisor owns lifecycle; littleguy owns minds |
| [0003](0003-attention-router-and-anti-chatter.md) | Event-driven wakes, anti-chatter, and budget breakers |
| [0004](0004-turing-pc-friction.md) | Hidden agent PCs pass by friction, not prose |
| [0005](0005-mcp-scoped-by-bearer-token.md) | One MCP endpoint, one entity per bearer token |
| [0006](0006-verified-kernels.md) | Verus proves the kernels; a mirror test keeps them honest |
| [0007](0007-connection-admission.md) | One limiter admits every player connection |
| [0008](0008-wakes-an-agent-books.md) | Wakes an agent books for itself |
| [0009](0009-accounts-live-outside-the-world.md) | Accounts live outside the world |
| [0010](0010-sandboxed-rhai-scripts.md) | Sandboxed Rhai scripts: data in, data out |
| [0011](0011-supervisor-state-lives-in-the-world-store.md) | Supervisor state lives in the world store |
| [0012](0012-downed-not-limbo.md) | Downed, not limbo: coming to wakes the mind, and death costs more |
| [0013](0013-shops-keep-their-stock-and-retreat-is-a-walk.md) | Shops keep their stock in a fixture, and a retreat is a walk |
| [0014](0014-a-wake-ends-when-its-mind-does.md) | A wake ends when its mind does, and owes only what it did not read |
| [0015](0015-the-supervisor-is-every-daemons-owner.md) | The supervisor is every daemon's owner: the Steward decides goals with guards and a council, and owns refine overlays with a baseline and the human veto |
| [0016](0016-council-approved-guardrails-text.md) | Exception: council-approved model text in an agent's guardrails (`refine = "free"`), bounded, guarded and vetoable |
| [0017](0017-using-an-item-in-a-fight-costs-a-turn.md) | Using an item in a fight costs a turn (`[combat] use_draws_strike`, `foe_memory_minutes`) |
| [0018](0018-character-cards.md) | Character cards anchor a persistent mind: `[cast.<id>.card]`, private, one mind per world, and `mud card import` drafts |
| [0019](0019-card-revisions-by-the-steward.md) | A mind revises its own card through the Steward: `mud_revise_card`, the goal kernel, a council, and the owner's roll back |
| [0020](0020-a-lorebook-known-by-who-heard-it.md) | A lorebook known only by who heard it: `lore.toml`, `known_by`, a wake's `lore` line, and rumours that travel on foot |
| [0021](0021-ties-are-facts-the-server-keeps.md) | Ties are facts the server keeps: `met`, debts and oaths in `world.db`, `lend`, `repay`, `forgive`, `swear`, `release`, and each wake's `you.ties` |
| [0022](0022-a-scene-director-gives-turns.md) | A scene director gives turns: with a player and two or more NPC minds in a room, one speaks at a time, a name goes next, up to `[supervisor.scene] max_turns` and `token_budget` |
| [0023](0023-minds-hosted-on-zerg.md) | Minds hosted on zerg: the MUD is a zerg app, puts each hosted agent's config, wakes it through zerg's owner relay, and trusts `X-Zerg-Agent` only with the gateway's upstream bearer; a destroy waits for the owner |
| [0024](0024-the-player-layer.md) | The player layer: a `persona` per player as untrusted text, an `ooc` session word for help, recaps and a narrator, and a mind's memories of a player through lg's `recall`, also on the observer |
| [0025](0025-story-arcs-with-a-dm.md) | Story arcs with a DM: `arcs.toml` (hook, hidden plot, ordered beats on what players did), progress kept by the world, a DM that only says when and adds guarded notes, and cues on each cast member's sheet |

Planned work that these decisions shape is in [the roadmap](../roadmap.md).
