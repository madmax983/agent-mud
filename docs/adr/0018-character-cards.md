# ADR 0018: Character cards anchor a persistent mind

Status: proposed. It is accepted when the owner merges it.

## Context

Character platforms (Character.AI, SillyTavern, Isekai Zero, OOC and
others) describe a character with a card: a persona, sample lines in its
voice, a scenario, and often a lorebook. The community trades cards as V1,
V2 and V3 JSON, or as PNG files that carry that JSON in a text chunk. Their
users complain most about forgetting and about drift: a character slowly
stops sounding like itself.

In the MUD, a cast entry describes a mind with one `persona` line and a
`goal`. That is too thin to anchor a mind that lives for weeks. The owner
decided two things on 2026-12-04:

- A card can be used in several worlds, but a mind lives in one world.
- A human writes every card, lore entry and arc. AI may draft one, and a
  human accepts the draft before it enters a pack. No mind writes its own
  card at run time.

## Decision

- **`[cast.<id>.card]` in `cast.toml`.** A card holds `voice`, `wants`,
  `fears`, `secrets`, `relationships` (`{ who, note }`) and `memories`.
  Each list holds at most 16 lines of at most 600 characters. A
  relationship names a cast entry of the same pack, never the entry
  itself. An unknown field fails the pack, as every other check does.
- **The card is part of the persona.** `WorldPack::persona_prompt` renders
  the persona, then the card, in a fixed section order, with each
  relationship under its display name. Every runtime (littleguy, harvest,
  plugin-agent) gets that text where it got the persona before. The text
  is fixed for the life of the pack, so it anchors the mind. Refine
  overlays still touch only guardrails (ADR 0016).
- **The card is private.** It reaches a mind's prompt and nothing else: no
  view, event, observer page or log shows it. `views_never_show_a_card`
  checks the look and the sheet.
- **One mind per world.** A mind is a cast entry of one pack, with its own
  data folder. Two worlds that use the same card text have two minds that
  share no memory. The card is text; the mind is the entity.
- **`mud card import <file> [--id <id>]` drafts an entry.** It reads a
  V1, V2 or V3 card from JSON or PNG (`ccv3` wins over `chara`), maps the
  description, personality and scenario to `persona` and the character's
  example lines to `voice`, and replaces `{{char}}` and `{{user}}`. It
  prints a draft with comments that list what it left out (greetings,
  system prompts, tags, a lorebook). It never writes a pack. A human
  reviews the draft and adds the room, the kind, the goal and the mind.

## Seed memories

`memories` are the character's memories at the start of the world. In
this ADR they are prompt text, always present. littleguy has no owner
request that writes an episode into its memory graph, so the MUD cannot
seed the graph itself. The roadmap records the ask. When it lands, the
supervisor writes the seed memories as episodes once, at the first start
of the mind, and the prompt keeps only the voice, wants, fears, secrets
and relationships.

## Consequences

- Prompts grow by the size of the card. The bounds keep a card under
  about 58 KB in the worst case. The crypt cards are under 1 KB each.
- A card imported from the internet is text a stranger wrote. It enters a
  pack only through a human, as all pack text does, so it is trusted pack
  text from then on. The importer never runs at play time.
- The lorebook (keyword lore that a mind gets only when it knows it) is
  the next step. The importer counts a card's lorebook entries and leaves
  them out until then.
