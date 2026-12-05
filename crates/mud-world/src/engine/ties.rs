//! Ties (ADR 0021): lend, repay, forgive, swear and release, and the
//! `met` row that speech, gifts and trades leave behind.

use serde_json::{Value, json};

use super::{Ctx, Done, Emit, ErrorCode, Fail, World};
use crate::event::{Event, EventKind};
use crate::ids::EntityId;
use crate::pack::EntityKind;
use crate::ties::{MAX_OATHS, MAX_TIES_SHOWN, Oath, debt_after_lend, repay_amount};

/// The kinds of event after which the actor and each recipient have met.
const MEETING_KINDS: [EventKind; 5] = [
    EventKind::Speech,
    EventKind::Emote,
    EventKind::Tell,
    EventKind::Give,
    EventKind::Trade,
];

impl World {
    /// Finds someone here who can hold a tie: not the actor, not a mob.
    fn tie_target(&self, actor: &EntityId, who: &str) -> Result<EntityId, Fail> {
        let target = self
            .find_here(actor, who)
            .filter(|t| t != actor)
            .ok_or_else(|| {
                Fail::new(ErrorCode::NoSuchTarget, format!("you see no {who:?} here"))
            })?;
        if self.state.entities[&target].kind == EntityKind::Mob {
            return Err(Fail::new(
                ErrorCode::Refused,
                format!("{} keeps no ties", self.state.entities[&target].name),
            ));
        }
        Ok(target)
    }

    /// Reads a positive amount of coin.
    fn tie_amount(&self, what: &str) -> Result<u64, Fail> {
        self.amount(what)
            .filter(|n| *n > 0)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| Fail::new(ErrorCode::BadArgs, "name a positive amount, such as 10s"))
    }

    /// `lend <amount> to <who>`: the coin moves, and the debt grows by it.
    pub(crate) fn lend(&mut self, ctx: &mut Ctx, actor: &EntityId, what: &str, to: &str) -> Done {
        let me = self.me(actor)?.clone();
        let target = self.tie_target(actor, to)?;
        let n = self.tie_amount(what)?;
        let short = self.pack.economy.currency.short.clone();
        let purse = u64::try_from(me.currency).unwrap_or(0);
        if purse < n {
            return Err(Fail::new(
                ErrorCode::InsufficientFunds,
                format!("you have only {}{short}", me.currency),
            ));
        }
        let delta = i64::try_from(n).map_err(|_| Fail::new(ErrorCode::BadArgs, "too much"))?;
        self.change_currency(ctx, actor, -delta);
        self.change_currency(ctx, &target, delta);
        let owed = debt_after_lend(self.state.ties.owed(&target, actor), n);
        self.state.ties.set_owed(&target, actor, owed);
        let tname = self.state.entities[&target].name.clone();
        let spec = Emit::new(
            EventKind::Give,
            Some(me.room.clone()),
            format!("{} lends {n}{short} to {tname}.", me.name),
        )
        .actor(actor, "lend")
        .target(&target)
        .tags(["coin".to_owned(), "debt".to_owned()])
        .data(json!({ "amount": n, "owed": owed }));
        self.emit(ctx, spec);
        Ok((
            format!("You lend {n}{short} to {tname}. {tname} owes you {owed}{short}."),
            json!({ "amount": n, "to": target, "owed": owed }),
        ))
    }

    /// `repay <amount> to <who>`: pays back at most what is owed and what
    /// the purse holds.
    pub(crate) fn repay(&mut self, ctx: &mut Ctx, actor: &EntityId, what: &str, to: &str) -> Done {
        let me = self.me(actor)?.clone();
        let target = self.tie_target(actor, to)?;
        let offered = self.tie_amount(what)?;
        let short = self.pack.economy.currency.short.clone();
        let tname = self.state.entities[&target].name.clone();
        let owed = self.state.ties.owed(actor, &target);
        if owed == 0 {
            return Err(Fail::new(
                ErrorCode::Refused,
                format!("you owe {tname} nothing"),
            ));
        }
        let purse = u64::try_from(me.currency).unwrap_or(0);
        let paid = repay_amount(owed, offered, purse);
        if paid == 0 {
            return Err(Fail::new(
                ErrorCode::InsufficientFunds,
                format!("you have only {}{short}", me.currency),
            ));
        }
        let delta = i64::try_from(paid).map_err(|_| Fail::new(ErrorCode::BadArgs, "too much"))?;
        self.change_currency(ctx, actor, -delta);
        self.change_currency(ctx, &target, delta);
        let left = owed - paid;
        self.state.ties.set_owed(actor, &target, left);
        let spec = Emit::new(
            EventKind::Give,
            Some(me.room.clone()),
            format!("{} repays {paid}{short} to {tname}.", me.name),
        )
        .actor(actor, "repay")
        .target(&target)
        .tags(["coin".to_owned(), "debt".to_owned()])
        .data(json!({ "amount": paid, "owed": left }));
        self.emit(ctx, spec);
        let tail = if left == 0 {
            "The debt is paid.".to_owned()
        } else {
            format!("You still owe {left}{short}.")
        };
        Ok((
            format!("You repay {paid}{short} to {tname}. {tail}"),
            json!({ "amount": paid, "to": target, "owed": left }),
        ))
    }

    /// `forgive <who>`: drops what they owe you.
    pub(crate) fn forgive(&mut self, ctx: &mut Ctx, actor: &EntityId, who: &str) -> Done {
        let me = self.me(actor)?.clone();
        let target = self.tie_target(actor, who)?;
        let tname = self.state.entities[&target].name.clone();
        let owed = self.state.ties.owed(&target, actor);
        if owed == 0 {
            return Err(Fail::new(
                ErrorCode::Refused,
                format!("{tname} owes you nothing"),
            ));
        }
        self.state.ties.set_owed(&target, actor, 0);
        let spec = Emit::new(
            EventKind::Emote,
            Some(me.room.clone()),
            format!("{} forgives {tname} a debt.", me.name),
        )
        .actor(actor, "forgive")
        .target(&target)
        .tags(["debt".to_owned()])
        .data(json!({ "forgiven": owed }));
        self.emit(ctx, spec);
        Ok((
            format!("You forgive {tname} the {owed} owed to you."),
            json!({ "to": target, "forgiven": owed }),
        ))
    }

    /// `swear <who> <oath>`: one oath to each entity; a new one replaces
    /// the old.
    pub(crate) fn swear(&mut self, ctx: &mut Ctx, actor: &EntityId, to: &str, text: &str) -> Done {
        let me = self.me(actor)?.clone();
        let target = self.tie_target(actor, to)?;
        let tname = self.state.entities[&target].name.clone();
        let ties = &mut self.state.ties;
        let replaced = ties
            .oaths
            .iter()
            .position(|o| &o.by == actor && o.to == target);
        if let Some(i) = replaced {
            ties.oaths.remove(i);
        } else if ties.sworn_by(actor).count() >= MAX_OATHS {
            return Err(Fail::new(
                ErrorCode::Refused,
                format!("you hold {MAX_OATHS} oaths already; ask to be released from one"),
            ));
        }
        ties.oaths.push(Oath {
            by: actor.clone(),
            to: target.clone(),
            text: text.to_owned(),
            at_ms: ctx.now,
        });
        let spec = Emit::new(
            EventKind::Emote,
            Some(me.room.clone()),
            format!("{} swears an oath to {tname}.", me.name),
        )
        .actor(actor, "swear")
        .target(&target)
        .text(text)
        .tags(["oath".to_owned()])
        .data(json!({ "replaced": replaced.is_some() }));
        self.emit(ctx, spec);
        Ok((
            format!("You swear an oath to {tname}."),
            json!({ "to": target, "replaced": replaced.is_some() }),
        ))
    }

    /// `release <who>`: ends the oath they swore you.
    pub(crate) fn release(&mut self, ctx: &mut Ctx, actor: &EntityId, who: &str) -> Done {
        let me = self.me(actor)?.clone();
        let target = self.tie_target(actor, who)?;
        let tname = self.state.entities[&target].name.clone();
        let ties = &mut self.state.ties;
        let Some(i) = ties
            .oaths
            .iter()
            .position(|o| o.by == target && &o.to == actor)
        else {
            return Err(Fail::new(
                ErrorCode::Refused,
                format!("{tname} has sworn you no oath"),
            ));
        };
        ties.oaths.remove(i);
        let spec = Emit::new(
            EventKind::Emote,
            Some(me.room.clone()),
            format!("{} releases {tname} from an oath.", me.name),
        )
        .actor(actor, "release")
        .target(&target)
        .tags(["oath".to_owned()]);
        self.emit(ctx, spec);
        Ok((
            format!("You release {tname} from the oath."),
            json!({ "to": target }),
        ))
    }

    /// Records `met` for an event: a social act meets the actor and each
    /// recipient. Mobs keep no ties, and a body line is no act.
    pub(crate) fn meet_by(&mut self, event: &Event) {
        if !MEETING_KINDS.contains(&event.kind) || event.is_body_line() {
            return;
        }
        let Some(actor) = event.actor.as_ref().map(|a| a.id.clone()) else {
            return;
        };
        let keeps = |id: &EntityId| {
            self.state
                .entities
                .get(id)
                .is_some_and(|e| e.kind != EntityKind::Mob)
        };
        if !keeps(&actor) {
            return;
        }
        let met: Vec<EntityId> = event
            .recipients
            .iter()
            .filter(|r| **r != actor && keeps(r))
            .cloned()
            .collect();
        for r in met {
            self.state.ties.meet(&actor, &r, event.at_ms);
        }
    }

    /// The `ties` part of `viewer`'s own sheet; `null` when it has none.
    /// It names only entities the world still holds, and lists at most
    /// [`MAX_TIES_SHOWN`] of each kind, so a wake stays small: the newest
    /// meetings and oaths, the largest debts. Oath words stay in
    /// `untrusted_text`.
    pub(crate) fn ties_view(&self, viewer: &EntityId) -> Value {
        let ties = &self.state.ties;
        let name = |id: &EntityId| self.state.entities.get(id).map(|e| e.name.clone());
        let mut met: Vec<(u64, String)> = ties
            .met
            .get(viewer)
            .into_iter()
            .flatten()
            .filter_map(|(id, at)| Some((*at, name(id)?)))
            .collect();
        met.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let met: Vec<String> = met
            .into_iter()
            .take(MAX_TIES_SHOWN)
            .map(|(_, n)| n)
            .collect();
        let largest = |mut v: Vec<(u64, String)>, who: &str| -> Vec<Value> {
            v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            v.into_iter()
                .take(MAX_TIES_SHOWN)
                .map(|(n, w)| json!({ who: w, "amount": n }))
                .collect()
        };
        let debts_out = largest(
            ties.debts
                .get(viewer)
                .into_iter()
                .flatten()
                .filter_map(|(to, n)| Some((*n, name(to)?)))
                .collect(),
            "to",
        );
        let debts_in = largest(
            ties.debts
                .iter()
                .filter_map(|(by, m)| Some((*m.get(viewer)?, name(by)?)))
                .collect(),
            "by",
        );
        let oaths = |mine: bool, who: &str| -> Vec<Value> {
            ties.oaths
                .iter()
                .rev()
                .filter(|o| {
                    if mine {
                        &o.by == viewer
                    } else {
                        &o.to == viewer
                    }
                })
                .filter_map(|o| {
                    let other = name(if mine { &o.to } else { &o.by })?;
                    Some(json!({ who: other, "oath": { "untrusted_text": o.text } }))
                })
                .take(MAX_TIES_SHOWN)
                .collect()
        };
        let sworn = oaths(true, "to");
        let sworn_to_you = oaths(false, "by");
        if met.is_empty()
            && debts_out.is_empty()
            && debts_in.is_empty()
            && sworn.is_empty()
            && sworn_to_you.is_empty()
        {
            return Value::Null;
        }
        json!({
            "met": met,
            "owes": debts_out,
            "owed": debts_in,
            "sworn": sworn,
            "sworn_to_you": sworn_to_you,
        })
    }
}
