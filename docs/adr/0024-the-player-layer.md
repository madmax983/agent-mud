# ADR 0024: The player layer

Status: proposed. It is accepted when the owner merges it.

## Context

Phases P1 to P4 of the persistent-minds plan made the characters deep:
cards, a lorebook, ties, scenes and hosted minds. The player is still a
name and a password. Phase P5 asks for three things on the player's side:

- a persona per account, so a player says who their character is;
- an `ooc` channel to an out-of-world narrator, for recaps and help;
- a read-only "memories of me" view, so a player sees what a mind
  remembers of them.

Exit: a human can ask Marta's mind what she remembers of them and see
only what Marta remembers.

Three facts shape the design:

- A mind keeps its memory in its own `lg serve`. lg had no owner request
  that reads memory without a model call. `notes` reads only the notes
  file.
- The world must not see out-of-character talk. An `ooc` line is no
  command, no event, no wake and no line in the command log.
- Player text is untrusted. It never enters a narrative or the
  instruction part of a prompt (the repository rules).

## Decision

### A persona is a field of the player's entity

`persona <text>` sets `Entity::persona`, `persona` shows it, and
`persona clear` clears it. It is at most 300 characters. Only a player
sets one: a cast member's description belongs to its pack and card, so
the verb refuses it. The world saves the field with the entity. An old
save loads with none.

`examine` puts the persona in the entity view as `untrusted_text`.
Each transport renders it as the player's own words, after the narrative:
"They describe themselves: …". The narrative never contains it. The view
holds no tier and no mind.

### `ooc` is a session word

`ooc` joins `password`, `logout` and `quit` as a session word. The
session answers it before the engine, so the line never reaches
`World::execute`, an event, a mind or the store. Only the asker sees the
answer, as `[ooc]` system lines.

- `ooc` or `ooc help`: what the channel does.
- `ooc recap`: the newest `[ooc] recap_events` events that reached the
  player, rendered as the terminal renders them. A recap moves no read
  mark.
- `ooc memories <who>`: see below.
- `ooc <question>`: the narrator answers, only when `[ooc] model` names
  a `[models]` alias. The prompt's instruction part is fixed. The data
  part is JSON: the question as `untrusted_text`, the player's own sheet,
  the recap views and the command list. It holds no other view. Each
  player may ask `[ooc] max_per_day` questions a day, and an answer waits
  at most `[ooc] timeout_ms`.

### A mind's memories of a player come from lg's `recall`

littleguy gets an owner request, `recall` (littleguy ADR 0061, milestone
M5.16). It runs the same search as the agent's `recall` tool, beside the
loop, with no model call. It answers `recalled` with hits: kind, text,
score, whether the fact is current, and when it was learned.

`ooc memories <who>` reads it this way:

1. `<who>` must name a cast member. A player is never a target.
2. The two must have met (`ties.met`, ADR 0021). Otherwise the answer is
   "has never met you", and no request goes to lg.
3. The supervisor finds the lg that plays the character, local or on
   zerg, and sends `recall` with the player's name as the query.
4. The MUD keeps only the hits that name the player as a whole word,
   case-insensitive. At most 20 hits come back, each cut to 400
   characters.

An lg older than M5.16 answers `recall` with an unknown-variant error.
The MUD then reads `notes` and keeps the notes that name the player, so
an old mind still answers. A mind with memory off answers that it keeps
no memory now. A sleeping mind is never started for this: the answer is
"not awake yet".

zerg relays `recall` through the owner route of an app (zerg Z15).

### The observer shows the same view, read-only

`/observer/memories?token=…` lists each character a littleguy mind plays
and the players it met. A link shows what that character remembers of
that player, with the same reader as `ooc memories`. The page sends no
write and no wake, and maud escapes every memory.

## Consequences

- A player can set who they are, catch up after time away, and ask the
  narrator for help, without the world hearing any of it.
- "Memories of me" is what the mind itself stored, filtered by name. A
  memory that names the player by a nickname does not show. A memory
  that names another player with the same word does show. The name
  filter is a privacy floor, not a guarantee of relevance.
- The narrator costs model tokens. It is off unless `[ooc] model` is
  set, and it is bounded per player per day.
- The narrator sees the player's sheet, which holds their ties and debts,
  but no other character's view. It may still be wrong about the game.
  Its answers are out of character and never enter the world.
- No new `lg.toml` key, so the littleguy pin stays. `recall` is optional:
  an older lg falls back to notes.

## Config changes

`[ooc]`: `model`, `max_per_day` (20), `recap_events` (12),
`timeout_ms` (30000). All four are in `mud.toml.example`.
