# ADR 0021: Ties are facts the server keeps

Status: proposed. It is accepted when the owner merges it.

## Context

The persistent-minds plan (phase P3, 2026-12-04) asks for the facts
between characters: who met whom, who owes whom, who swore what. Story
apps keep these in the narrator's context, so a long chat forgets a debt
or invents one. In the MUD each character is its own mind with its own
memory. If a debt lives only in two memories, the two can disagree, and
neither can be checked.

A debt is like HP or coin. It is a fact of the world, so the server
keeps it (ADR 0001). A mind keeps only what it feels about the fact.

## Decision

- **`WorldState::ties`.** Three rows, saved with the snapshot in
  `world.db`. A save from before this ADR loads with no ties.
  - `met`: for each entity, whom it met and when last. A `say`, an
    `emote`, a `tell`, a `give` or a trade meets its actor and each
    recipient, both ways. A body line (a collapse, a death) meets no one.
  - `debts`: what each debtor owes each creditor. A zero debt has no row.
  - `oaths`: one per swearer and recipient, with its words and its time.
- **Five commands, all through `World::execute`.**
  - `lend <amount> to <who>` moves the coin and adds it to the debt.
  - `repay <amount> to <who>` pays at most what is owed and what the
    purse holds. It moves that coin and lowers the debt by it.
  - `forgive <who>` drops what they owe you.
  - `swear <who> <oath>` makes an oath. A new oath to the same entity
    replaces the old one. One entity holds at most 8 oaths.
  - `release <who>` ends the oath that entity swore you.
  Each target stands in your room and is not you. A mob keeps no ties: it
  meets no one, owes nothing and takes no oath.
- **Oath words are untrusted.** A `swear` is speech. The event carries the
  words in `untrusted_text`, and its narrative never quotes them. The
  sheet shows them as `{ "untrusted_text": ... }`.
- **Each wake shows its own ties.** `sheet_view` adds `ties` to the
  viewer's own sheet: `met`, `owes`, `owed`, `sworn` and `sworn_to_you`.
  It lists at most 12 of each: the newest meetings and oaths, and the
  largest debts. It names only entities the world still holds. The
  supervisor copies `ties` into the wake's `you` block. No other view
  shows a tie, and an entity with none has no `ties` key.
- **Proofs.** `formal/verus/src/ties.rs` mirrors `debt_after_lend`,
  `repay_amount`, `MAX_OATHS` and `MAX_TIES_SHOWN`. The ledger model
  folds any sequence of loans, repayments and forgiveness:
  - `lemma_the_debt_is_lent_less_paid`: the debt is always what was
    lent, less what was paid and forgiven, while no loan saturates.
  - `lemma_never_repaid_beyond_the_loans`: the repayments never pass
    the loans.
  - `lemma_a_repayment_fits_the_purse`: no repayment pays more than the
    purse holds, or more than is owed.

## Consequences

- Two minds can disagree about a debt, but the world cannot. A mind that
  forgets one sees it again at its next wake.
- Coin stays conserved: a loan and a repayment move coin between two
  purses, as `give` does. Tests check it.
- Ties need play to change. No mind can write a tie without a command,
  so a tie is as trustworthy as the event log.
- The plan named a fourth row, `employer`. It is left out. The pack has
  no work or wages for it to drive, so it would be a label only. It
  waits for a pack that pays wages.
- A debt is only a fact. Nothing collects it, and no reputation follows
  a broken oath. A later ADR can add those as pack data.
- `forgive` and `release` need the other entity in the room. A debt can
  outlive a meeting, but a scene settles it face to face.
