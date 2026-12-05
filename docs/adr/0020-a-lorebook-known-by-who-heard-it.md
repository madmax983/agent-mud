# ADR 0020: A lorebook, known only by who heard it

Status: proposed. It is accepted when the owner merges it.

## Context

Character platforms keep their worlds consistent with a lorebook:
SillyTavern's World Info, AI Dungeon's Story Cards, OOC's Keyword Book.
Each entry has trigger words. When the chat names one, the entry's text
goes into the model's context. One narrator plays the whole cast, so
every character "knows" every entry.

In the MUD each persistent character is its own mind, and information is
strictly local (ADR 0001). A character must not know what it was never
told. The persistent-minds plan (phase P2, 2026-12-04) asks for a lorebook
gated by who knows each entry, where a rumour moves only as fast as
someone carries it.

## Decision

- **`lore.toml` in a pack.** It is optional. Each `[lore.<id>]` entry has
  1 to 8 `keys` (at most 40 characters each, kept in lower case), a
  `text` of at most 600 characters, and who knows it from the start:
  - `known_by`, a list of cast ids;
  - `everyone = true`, for common knowledge;
  - `rooms`, for anyone who stands in one of those rooms, while there (a
    plaque, or what every local knows).
  An entry known by nobody is refused. `spreads = false` keeps a secret
  even when its holder speaks of it. `mud check` checks every entry.
- **A wake carries what its entity knows and hears named.** The supervisor
  joins the speech (`untrusted_text`) and the narrative lines of the
  wake's events. In pack order, `lore_take` takes an entry only when the
  entity knows it and a key occurs as a whole word, case ignored. It
  takes at most 4 entries and 1200 characters. The wake message gets one
  `lore` line, as data, above the room. Every mind that reads
  `wake_message` gets it: littleguy, harvest and ambient minds.
- **Speech teaches.** A `say` teaches each entry it names to the others in
  the speaker's room, by `lore_learns`. The speaker must know the entry,
  the entry must spread, and the hearer must not be a mob. A `tell` does
  not teach, and neither does an emote or a notice. Who learned what is
  `WorldState::lore_learned`: it only grows, it is saved with the
  snapshot, and no view shows it. A save from before the lorebook loads
  with nobody having learned anything.
- **Proofs.** `formal/verus/src/lore.rs` mirrors `lore_take`,
  `lore_learns` and the two limits:
  - `lemma_only_known_entries_are_taken`: a character never receives an
    entry it does not know.
  - `lemma_the_pick_keeps_its_budget`: a wake never passes 4 entries or
    1200 characters.
  - `lemma_a_rumour_travels_only_on_foot`: take an entity that stays in
    one room. If no one who knows an entry ever stands in that room, the
    entity never learns the entry, whatever is said elsewhere.
- **Card import.** `mud card import` drafts a card's `character_book` as
  `lore.toml` entries known only to that character. It leaves out a
  disabled entry, an entry with regex keys, and an entry with no key or
  no text, and says how many it left out.

Lore text is the pack author's, as a persona is (ADR 0018). It goes in
the wake as data, not as `untrusted_text`. A player's words only trigger
an entry; they never become one.

## Consequences

- A mind knows what its character would know. A player who says "drift"
  to Torin gets an answer that draws on Torin's lore. Said to Marta, it
  gets nothing, until someone tells her.
- Knowledge spreads by play, in the world's own physics, and the
  observer can trust that a rumour reached the forge on foot.
- The scope is smaller than the plan. Packs have no regions or factions,
  so an entry is known by cast, by room or by everyone. The plan's
  link from a told fact to the memory episode it came from waits on
  littleguy's episode write (roadmap ask 19). Until then a learned entry
  reaches the mind's memory only as part of its wake.
- A `tell` does not spread lore. Letting it would let a rumour cross the
  map in one line. A later ADR can add it, with its own lemma.
