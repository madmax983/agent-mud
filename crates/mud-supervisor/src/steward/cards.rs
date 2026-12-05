//! Card revisions (ADR 0019): an agent revises its own card through the
//! Steward.
//!
//! An agent asks with `mud_revise_card`. The supervisor queues the ask, and
//! each pass moves the queue into the row, where it is kept. The oldest
//! pending revision then meets the same gates as a goal: the text guard,
//! the proved [`vet::goal_verdict`] with the day's card accepts as its cap,
//! and a council ballot. An accepted revision is written durably, then the
//! Steward renders the persona again with every accepted revision over the
//! pack's card and sends it to the daemon. The owner's roll back drops
//! every accepted revision, and none of them is accepted again.

use mud_world::EntityId;
use mud_world::card::{CardDef, CardEdit, MAX_LINE_CHARS};

use super::council::Ballot;
use super::state::{CardProposal, CardRow};
use super::vet::{self, GoalAsk, GoalCaps, GoalVerdict, TextLimits, TextVerdict};
use super::{CardLine, CardView, OwnedDaemons, Run, Steward, StewardNote, cut};
use crate::budget::BudgetLevel;
use crate::littleguy::PersonaText;

/// The most lines one revision may add and drop together.
pub const MAX_EDIT_LINES: usize = 3;

/// Why a revision fails the guard before any vote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardGuard {
    /// It passes.
    Ok,
    /// Bad text: a hidden character, markup, a link, a denied phrase, or a
    /// line or a reason that is too long.
    Text,
    /// It was declined or rolled back before.
    Repeat,
    /// Too many lines, or it does not apply to the card as it stands.
    Shape,
}

/// The guard on `p` over `card`, the card as it stands: shape first, then
/// each added line and the reason through the goal text guard.
#[must_use]
pub fn guard(
    p: &CardProposal,
    card: &CardDef,
    row: &CardRow,
    declined: impl Fn(u64) -> bool,
    why_chars: usize,
    extra: &[String],
) -> CardGuard {
    let lines = p.edit.add.len() + p.edit.drop.len();
    if lines == 0 || lines > MAX_EDIT_LINES || card.clone().apply(&p.edit).is_err() {
        return CardGuard::Shape;
    }
    let limits = TextLimits {
        title_chars: MAX_LINE_CHARS,
        why_chars,
    };
    // A drop-only revision still has its reason checked.
    let titles: Vec<&str> = if p.edit.add.is_empty() {
        vec!["drop"]
    } else {
        p.edit.add.iter().map(String::as_str).collect()
    };
    let text_ok = titles
        .iter()
        .all(|t| vet::goal_text(t, &p.reason, limits, extra, |_| false) == TextVerdict::Ok);
    if !text_ok {
        return CardGuard::Text;
    }
    let digest = p.digest();
    if declined(digest) || row.vetoed.contains(&digest) {
        return CardGuard::Repeat;
    }
    CardGuard::Ok
}

/// The observer's view of a card row.
#[must_use]
pub fn view(row: &CardRow) -> CardView {
    let line = |p: &CardProposal| CardLine {
        id: p.id,
        list: p.edit.list.name().to_owned(),
        drop: p.edit.drop.clone(),
        add: p.edit.add.clone(),
    };
    CardView {
        accepted: row.accepted.iter().map(line).collect(),
        pending: row.pending.iter().map(line).collect(),
    }
}

/// A short summary of a revision for a note: the list, and how many lines
/// it drops and adds. It holds no agent text.
fn summary(edit: &CardEdit) -> String {
    format!(
        "{} -{} +{}",
        edit.list.name(),
        edit.drop.len(),
        edit.add.len()
    )
}

impl Steward {
    /// The card step of a pass: takes the queued revisions, decides the
    /// oldest pending one when `decide`, and brings the daemon's persona
    /// in line with the accepted revisions.
    pub(super) async fn cards(
        &self,
        d: &dyn OwnedDaemons,
        e: &EntityId,
        run: &mut Run,
        now: u64,
        level: BudgetLevel,
        decide: bool,
    ) {
        let queued = self.sup.take_card_revisions(e);
        if !self.cfg.card_revisions {
            for _ in queued {
                self.card_note(e, "card_off", None);
            }
            return;
        }
        for q in queued {
            let s = summary(&q.edit);
            if run.row.card.propose(q.edit, q.reason, q.at_ms) {
                run.dirty = true;
                let id = i64::try_from(run.row.card.ids).ok();
                self.publish(e, "card", id, "proposed", "proposed", None, Some(&s));
            } else {
                self.card_note(e, "card_declined_full", Some(s));
            }
        }
        if decide
            && level != BudgetLevel::Hard
            && let Some(p) = run.row.card.pending.first().cloned()
        {
            self.one_card(d, e, run, &p, now, level).await;
        }
        self.sync_persona(d, e, run, true).await;
    }

    /// The card of `e` as it stands: the pack's, with the accepted
    /// revisions over it.
    fn card_now(&self, e: &EntityId, run: &Run) -> CardDef {
        self.sup.game().read(|w| {
            w.pack()
                .cast
                .get(e)
                .map(|c| c.card.revised(&run.row.card.edits()))
                .unwrap_or_default()
        })
    }

    /// Decides one pending revision.
    async fn one_card(
        &self,
        d: &dyn OwnedDaemons,
        e: &EntityId,
        run: &mut Run,
        p: &CardProposal,
        now: u64,
        level: BudgetLevel,
    ) {
        let card = self.card_now(e, run);
        let verdict = guard(
            p,
            &card,
            &run.row.card,
            |digest| run.row.card_declined(digest),
            self.cfg.why_chars,
            &self.cfg.deny_phrases,
        );
        let ballots = run.row.ballots.today(now);
        let can_vote = self.judge.is_some()
            && level == BudgetLevel::Normal
            && ballots < self.cfg.max_council_votes_per_day;
        // Card revisions reuse the proved goal kernel: no check interval,
        // no active slate, the day's card accepts as the day's cap.
        let ask = GoalAsk {
            text_ok: verdict == CardGuard::Ok,
            check_minutes: 0,
            active: 0,
            accepted_today: run.row.card.accepts.today(now),
            can_vote,
            age_ms: now.saturating_sub(p.at_ms),
        };
        let caps = GoalCaps {
            min_check: 0,
            max_active: 1,
            max_per_day: self.cfg.max_card_accepts_per_day,
            ttl_ms: self.cfg.proposal_ttl_hours.saturating_mul(3_600_000),
        };
        match vet::goal_verdict(ask, caps) {
            GoalVerdict::Wait => {}
            GoalVerdict::Decline => {
                let code = match verdict {
                    CardGuard::Text => "card_declined_text",
                    CardGuard::Repeat => "card_declined_repeat",
                    CardGuard::Shape => "card_declined_shape",
                    CardGuard::Ok => "card_declined_stale",
                };
                self.card_decline(e, run, p, code, None);
            }
            GoalVerdict::Admit => {
                let brief = d.brief(e).unwrap_or_else(|| PersonaText {
                    name: String::new(),
                    persona: String::new(),
                    goal: String::new(),
                    body: String::new(),
                });
                let current = card.list(p.edit.list).to_vec();
                let (yes, no, reasons) = self.card_council(e, &brief, p, &current).await;
                run.row.ballots.cast(now);
                run.dirty = true;
                if vet::council_majority(yes, self.cfg.council_members) {
                    self.card_accept(e, run, p, now, [yes, no], reasons);
                } else {
                    self.card_decline(e, run, p, "card_declined_council", Some([yes, no]));
                }
            }
        }
    }

    /// The council on one revision. A failed vote counts as a no.
    async fn card_council(
        &self,
        e: &EntityId,
        brief: &PersonaText,
        p: &CardProposal,
        current: &[String],
    ) -> (u32, u32, Vec<String>) {
        let Some(judge) = &self.judge else {
            return (0, self.cfg.council_members, Vec::new());
        };
        let (mut yes, mut no, mut reasons) = (0, 0, Vec::new());
        for member in 0..self.cfg.council_members {
            let ballot = Ballot::card(member, brief, &p.edit, current, &p.reason);
            match judge.vote(&ballot).await {
                Ok((vote, usage)) => {
                    self.sup.record_spend(e, usage);
                    if vote.yes {
                        yes += 1;
                    } else {
                        no += 1;
                    }
                    reasons.extend(vote.reason);
                }
                Err(err) => {
                    tracing::warn!(entity = %e, error = %err, "a council vote failed; it counts as a no");
                    no += 1;
                }
            }
        }
        (yes, no, reasons)
    }

    /// Accepts `p`: written durably before the persona changes. A failed
    /// write leaves it pending for the next pass.
    fn card_accept(
        &self,
        e: &EntityId,
        run: &mut Run,
        p: &CardProposal,
        now: u64,
        votes: [u32; 2],
        reasons: Vec<String>,
    ) {
        let saved = run.row.card.clone();
        run.row.card.pending.retain(|q| q.id != p.id);
        run.row.card.accepted.push(p.clone());
        run.row.card.accepts.reserve(now);
        if !self.write(e, run, true) {
            run.row.card = saved;
            return;
        }
        self.publish_full(super::StewardEvent {
            entity: e.clone(),
            item: "card".into(),
            id: i64::try_from(p.id).ok(),
            action: "accepted".into(),
            code: "accept".into(),
            votes: Some(votes),
            text: Some(cut(&summary(&p.edit))),
            reasons,
        });
        self.card_note(e, "card_accepted", Some(summary(&p.edit)));
    }

    /// Declines `p` and remembers its digest.
    fn card_decline(
        &self,
        e: &EntityId,
        run: &mut Run,
        p: &CardProposal,
        code: &str,
        votes: Option<[u32; 2]>,
    ) {
        run.row.card.pending.retain(|q| q.id != p.id);
        run.row.decline_card(p.digest());
        run.dirty = true;
        let s = summary(&p.edit);
        self.publish(
            e,
            "card",
            i64::try_from(p.id).ok(),
            "declined",
            code,
            votes,
            Some(&s),
        );
        self.card_note(e, code, Some(s));
    }

    /// Sends the persona with the accepted revisions to the daemon when it
    /// differs from what the daemon holds. `running` owes a `reload`.
    pub(super) async fn sync_persona(
        &self,
        d: &dyn OwnedDaemons,
        e: &EntityId,
        run: &mut Run,
        running: bool,
    ) {
        let edits = run.row.card.edits();
        if edits.is_empty() && !run.card_synced {
            return;
        }
        let wanted = self
            .sup
            .game()
            .read(|w| w.pack().persona_prompt_with(e, &edits));
        let held = d.brief(e).map(|b| b.persona);
        if held.as_deref() == Some(wanted.as_str()) {
            return;
        }
        match d.set_persona(e, wanted).await {
            Ok(()) => {
                run.card_synced = !edits.is_empty();
                if running {
                    run.reload_owed = true;
                }
            }
            Err(err) => {
                tracing::warn!(entity = %e, error = %err, "rewriting a daemon's persona failed");
            }
        }
    }

    /// The owner's roll back (ADR 0019): every accepted revision of
    /// `entity` goes, durably, and none is accepted again. The persona
    /// follows at the next pass. Answers how many went, or `None` when
    /// the Steward does not keep `entity` or the write failed.
    pub async fn roll_back_card(&self, entity: &EntityId) -> Option<usize> {
        if !self.daemons.iter().any(|d| d.entities().contains(entity)) {
            return None;
        }
        let mut runs = self.runs.lock().await;
        let run = runs.entry(entity.clone()).or_default();
        let saved = run.row.card.clone();
        let gone = run.row.card.roll_back();
        if !self.write(entity, run, true) {
            run.row.card = saved;
            return None;
        }
        drop(runs);
        self.publish(entity, "card", None, "rolled_back", "owner", None, None);
        self.card_note(entity, "card_rolled_back", None);
        Some(gone)
    }

    fn card_note(&self, e: &EntityId, code: &str, title: Option<String>) {
        self.sup.steward_note(
            e,
            StewardNote {
                code: code.to_owned(),
                goal: None,
                title,
            },
        );
    }
}
