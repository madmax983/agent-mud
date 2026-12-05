# ADR 0023: Minds hosted on zerg

Status: proposed. It is accepted when the owner merges it.

## Context

Each persistent mind is an `lg serve` that the supervisor starts on the
MUD's own host (ADR 0002). The supervisor writes its `lg.toml`, talks to
it over a Unix socket, and reads its cost ledger from disk. zerg
(wheelhorsedev/zerg) runs littleguy agents on Fly Sprites for an owner.
It provisions each agent, writes its config, reaches its owner hook, and
serves an MCP gateway with roles and grants.

The persistent-minds plan (phase P4, 2026-12-04) asks for a
`[minds] persistent = "zerg"` runtime. The supervisor provisions each
character as a zerg agent, drives it through its hook, and gives it a
gateway role with the MUD's toolsets only. The Steward talks to lg
through zerg's owner routes. Exit: one world runs with local and
zerg-hosted minds side by side, and a destroy still waits for owner
approval.

Three facts shape the design:

- The MUD never holds the Fly or Sprites token. Only zerg calls a Sprite.
- A MUD token speaks for exactly one entity (ADR 0005). Tokens live in
  memory, so a restart of the MUD issues new ones.
- zerg's gateway keeps no secret per agent. An upstream credential
  belongs to the upstream (zerg ADR 0012).

## Decision

### The MUD is a zerg app

zerg registers the MUD as an **app** of one owner. It has a name (such as
`crypt`) and a token, `zapp.<app>.<mac>`. The MUD reads the token from
the environment (`token_env`, default `ZERG_APP_TOKEN`), never from a
file. Each hosted character is a zerg agent named `<app>-<entity>`, owned
by the app's owner. zerg serves the app at `/apps/v1`:

| Route | What it does |
|---|---|
| `PUT /apps/v1/agents/{agent}` | Creates the agent, or updates its config. The body is `{ "config_toml": ... }`: the persona, the card and the model, with no `owner`, `[ui]`, `[heartbeat]` or `[[mcp.server]]`. zerg adds its own entries, and grants the agent the app's role. A config with `[[mcp.server]]`, `[hooks]` or `[fleet]` answers 422. It answers `202` while the Sprite comes up and `200` once lg answers. A failed create answers `502` with `{"state": "failed", "reason": ...}`, which the MUD reads as the `failed` state |
| `GET /apps/v1/agents/{agent}` | The agent's state: `provisioning`, `ready`, `failed` with a reason, or `destroy_pending` |
| `POST /apps/v1/agents/{agent}/owner` | Sends one lg owner request (the JSON line of the socket protocol) to the agent's owner hook and returns lg's answer. Only the kinds the MUD uses pass: `chat`, `approvals`, `plans`, `notes`, `decide`, `overlays`, `overlay_show`, `overlay_put`, `overlay_activate`, `refine_propose`, `reload` and `recall` (ADR 0024). `approve`, `deny` and `chat_stream` answer 403: the relay never approves a tool call, and a wake uses plain `chat` |
| `DELETE /apps/v1/agents/{agent}` | Files a destroy and answers 202 with its `id`. The agent is `destroy_pending` until the owner approves it on zerg's home page, as every destroy does (zerg ADR 0005). An agent with no Sprite yet is removed at once: `200` with `{"id": null, "removed": true}` |

An app reaches only its own agents. A name outside `<app>-` answers 404,
and a name zerg's agent rule refuses answers 422. An entity id maps to
its agent name in lower case, with `_` as `-`. Two entities that map to
one name fail at start.

### The MUD's toolsets forward the agent

A local agent's `lg.toml` names the MUD twice, as the servers `world`
(look, sheet, wakes, card revisions) and `mud` (events and commands),
with different flow labels. lg names a tool `<server>__<tool>`, so the
prompts call `world__…` and `mud__…`. zerg's toolset name is the lg
server id (zerg ADR 0012), so zerg registers the MUD's `/mcp` as two
gateway upstreams, `world` and `mud`, both with `--forward-agent`. The
app's role grants those two toolsets and nothing else. One zerg serves
one MUD app for now, as the toolset names are global in zerg. zerg calls the MUD with one upstream bearer (`ZERG_GW_<APP>_TOKEN`
in zerg, `upstream_token_env` in the MUD) and adds
`X-Zerg-Agent: <agent>`, the agent that zerg itself authenticated. zerg
overwrites any `X-Zerg-Agent` the caller sent.

The MUD's `/mcp` acts as an entity for that bearer only with the header.
The header must name `<app>-<entity>` for an entity the MUD hosts on
zerg. The MUD then acts as that entity's own token, with its own
`mud_events` cursor. zerg's gateway sends the header on `tools/call`
only. So the bearer alone may open a session and list the tools, but it
is no entity: each tool call on it fails as not authenticated.
So one entity per caller still holds (ADR 0005), and a MUD restart sends
nothing to zerg.

### The supervisor drives a zerg mind as a local one

`ZergMind` is a mind like `LittleguyMind`. Both speak one protocol, so
they share the wake message, the persona and the card. Only the link
changes:

- `ensure` sends the rendered config (`PUT`) on the first wake, and again
  after a card revision or a persona change. A wake while the agent is
  `provisioning` fails as `Unavailable`, and the router retries it as any
  lost wake (ADR 0014).
- `wake` sends `chat` with the wake id as its message id, so a retry
  delivers once.
- The ledger is on the Sprite, so the spend comes from each reply's
  `usage`. A heartbeat on the Sprite spends what
  the MUD does not see. Turn the heartbeat off in a hosted agent's
  config, which the MUD writes.
- The Steward reaches an agent through one `LgLink`: a socket path for a
  local daemon, and the app's owner route for a zerg agent. Its guards,
  council and owner veto do not change.

### Config

```toml
[minds]
persistent = "zerg"                      # every persistent mind on zerg

[zerg]
url = "https://zerg.example"
app = "crypt"
token_env = "ZERG_APP_TOKEN"             # zapp.crypt.<mac>
upstream_token_env = "MUD_ZERG_UPSTREAM_TOKEN"
entities = ["marta"]                     # these run on zerg, whatever their tier says
```

`entities` lets one world run local and hosted minds side by side, which
is the exit of P4.

## Consequences

- No Fly or Sprites token, and no model key, reaches the MUD for a hosted
  mind. zerg forwards model keys to the Sprite (zerg ADR 0009).
- The MUD's `/mcp` must be on a public URL zerg can reach, as it already
  is for remote MCP clients.
- zerg must build the app routes, the app role and `--forward-agent`.
  They are zerg's milestone Z15 (zerg ADR 0015), in a zerg PR. Until
  then a hosted mind's first wake fails with the status zerg answered,
  and the router retries it as any lost wake. A `[zerg]` with no URL,
  a bad app name or an unset variable fails at start.
- A hosted mind costs a network round trip per wake, and the Sprite's
  wake time when it slept. The wake bound of its tier covers both.
- A destroy goes through zerg only, so it always waits for the owner.
  The MUD never deletes a Sprite.
