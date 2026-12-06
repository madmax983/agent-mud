# ADR 0025: Story arcs with a DM

Status: proposed. It is accepted when the owner merges it.

## Context

Phases P1 to P5 of the persistent-minds plan gave each character a card,
lore, ties, scenes, a home on zerg, and a player layer. Each character
still pursues only its own goal. Nothing ties the cast into one story
that unfolds over days. Phase P6 asks for:

- arc files with a hidden plot, a hook and beats;
- a DM mind that proposes beats;
- the Steward and the rules gating them.

Exit: a short arc (the crypt) runs over two real days, with persistent
NPCs reacting to what players did.

Three rules of the repository shape the design:

- Code builds the world; a model only names and describes. A model never
  moves an arc.
- The server owns physics. A mind has no side door into `WorldState`.
- Untrusted text stays in `untrusted_text`.

## Decision

### An arc is pack data

A pack may ship `arcs.toml`. An arc has a `title`, a `hook` that players
see, a hidden `plot` that only the DM reads, and up to 12 `beats` in
order. A beat has:

- `after_minutes`: how long it waits after the arc started or the beat
  before it.
- `requires`: up to 4 conditions, all of which must hold. Each names
  something a player did:
  - `entered`: a player entered a room since the arc started;
  - `slain`: a player slew a cast member since the arc started;
  - `holds`: a player carries an item of a prototype now;
  - `met`: a player has met a cast member (ADR 0021);
  - `flag`: a world flag is set, so a pack's script can mark anything.
- `public`: what players hear of the beat once it fires.
- `cast`: a cue for each cast member it involves, in the pack's words.

The pack check refuses:

- an unknown room, cast member or item;
- a cue to a member that no ambient or persistent mind plays, which
  covers players, Turing PCs and mobs;
- a beat that does nothing;
- any field out of its bounds.

The shipped crypt pack has one arc, "The restless warden". It has four
beats over at least 42 hours, about a bound warden and the bone charm.

### The world keeps the arc's progress

`WorldState::story` holds, per arc:

- when it started;
- the fired beats, with when each fired and the DM's notes;
- the watched rooms that a player entered;
- the watched cast members that a player slew.

The event hook records what players do (`story_witness`, beside
`meet_by`). Only a human actor's `enter` counts, and only a `death` whose
killer is human. A finished arc records nothing.

The arc changes in two ways only:

- `World::story_step` starts each arc at the first pass.
- `World::fire_beat` fires a beat. It fires only the arc's next beat,
  and only when the proved `beat_due` says the beat is due:
  - all earlier beats fired;
  - its conditions hold;
  - its wait passed.

Both are the server's own steps, like `tick`. No mind calls them.

### The DM only says when, and adds notes

The story director (`mud_supervisor::story::Director`) runs a pass every
`[story] every_secs`. The world answers the due beats. Nothing is due in
an empty world, so such a pass makes no model call. For each due beat:

- **With no `[story] dm_model`:** the beat fires at once.
- **With one:** the DM reads the arc's title, hook and plot, what fired
  so far, the next beat with its cues, and the newest player acts. Each
  act and each line said goes in as `untrusted_text`. The DM answers JSON
  with two parts:
  - `fire`: now, or hold;
  - `notes`: a note to each cued member, which should say what these
    players did.

The DM never picks a beat, skips one, or writes a cue. It may hold a
beat, but never past `max_hold_minutes` after the beat came due: then
the beat fires with no notes. A failed, late or unparsable answer holds
the beat.

A note is kept only when all of these hold:

- it passes the Steward's text guard (`vet::goal_text`: no markup, no
  link, no denied phrase);
- it goes to a member the beat cues (`note_kept`, proved);
- it has 1 to 300 characters.

### A fired beat cues its cast

A cued member's own sheet holds `story`, which `you.story` in each wake
copies. It has the pack's cue, and the DM's note as
`dm_note.untrusted_text`. It stays until the arc's next beat. The
director fires a macro tick for each cued member. Its why line says that
the story asks something, and the member acts on it in its own way. A
member that a player acted near lately defers the tick, as every macro
tick does, so the player's next act wakes it with the cue on its sheet.
No view of another entity shows a cue. Players get no cue.

Players read `ooc story` (ADR 0024): each arc's hook, and the public
line of each fired beat. The observer shows each arc's progress, and the
feed has a `story` line for each fired, held or refused beat.

### Proofs

`formal/verus/src/story.rs` proves `beat_due` and `note_kept`. It also
models an arc as a fold of attempts to fire, and proves three facts:

- the fired beats are the arc's first beats, in order, each once;
- no run fires past the end;
- each beat waited its time after the beat before it.

## Consequences

- A story moves only because players did something, and only in the
  order the author wrote. Its timing gives the DM a voice, and the
  author's cues give the characters theirs.
- The DM costs one model call per due beat per pass while it holds, and
  nothing otherwise. Without a DM model the feature costs nothing.
- An arc is linear. A branch is two arcs, or a `flag` condition that a
  script sets. Branching beats are left for later.
- The DM is a plain model call, not an `lg serve`. It keeps no memory;
  the world's record of the arc and the digest of player acts are its
  memory. A DM on littleguy (mercer's pattern) can replace it behind the
  same gate later.
- A note is model text about players, so it is untrusted everywhere it
  goes.

## Config changes

`[story]`: `enabled` (true), `dm_model` (unset), `every_secs` (300),
`max_hold_minutes` (240), `digest_events` (30), `timeout_ms` (60000). All
of them are in `mud.toml.example`.
