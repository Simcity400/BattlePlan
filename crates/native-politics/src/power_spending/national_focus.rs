use std::collections::BTreeMap;

use dataset::fold::In;
use dataset::handover::Kept;
use game_model::calendar::HOURS_PER_DAY;
use replay_data::rows::{PowerCause, PowerCurrency, PowerIdentity, PowerOperation};
use widget_data::model::{CodecError, Reader, Writer};

use crate::focus::text_of;

pub(super) const FIELDS: [&str; 2] = ["current", "continuous"];
pub(super) const CHANGE_FIELDS: [&str; 6] = ["epoch", "currency", "operation", "requested_delta_raw", "cause", "identity"];
pub(super) const CATEGORY: &str = "focus";
pub(super) const SAVED: &str = "focus:saved";
pub(super) const UPKEEP_MODIFIER: &str = "gain_focus";
pub(super) const UPKEEP_EFFECT: &str = "political_power_cost";

pub(super) type Id = (u64, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Upkeep,
    Pick(Id),
}

impl Role {
    pub(super) fn put(self, w: &mut Writer) {
        let (code, (a, b)) = match self {
            Role::Upkeep => (0, (0, 0)),
            Role::Pick(focus) => (1, focus),
        };
        w.u8(code);
        w.u64(a);
        w.u64(b);
    }

    pub(super) fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let (code, focus) = (r.u8()?, (r.u64()?, r.u64()?));
        match code {
            0 => Ok(Role::Upkeep),
            1 => Ok(Role::Pick(focus)),
            _ => Err(CodecError::BadNumber),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Watched {
    now: Option<bool>,
    today: Option<bool>,
    yesterday: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pick {
    pub(super) focus: Id,
    pub(super) item: Id,
    pub(super) paid: i128,
}

fn put_watched(watched: &Watched, w: &mut Writer) {
    for state in [watched.now, watched.today, watched.yesterday] {
        w.opt(&state, |w, &on| w.bool(on));
    }
}

fn watched_of(r: &mut Reader<'_>) -> Result<Watched, CodecError> {
    Ok(Watched { now: r.opt(Reader::bool)?, today: r.opt(Reader::bool)?, yesterday: r.opt(Reader::bool)? })
}

fn put_seen(&(epoch, sequence): &(u64, u64), w: &mut Writer) {
    w.u64(epoch);
    w.u64(sequence);
}

fn seen_of(r: &mut Reader<'_>) -> Result<(u64, u64), CodecError> {
    Ok((r.u64()?, r.u64()?))
}

fn put_pick(pick: &Pick, w: &mut Writer) {
    for word in [pick.focus.0, pick.focus.1, pick.item.0, pick.item.1] {
        w.u64(word);
    }
    w.i128(pick.paid);
}

fn pick_of(r: &mut Reader<'_>) -> Result<Pick, CodecError> {
    Ok(Pick { focus: (r.u64()?, r.u64()?), item: (r.u64()?, r.u64()?), paid: r.i128()? })
}

pub(super) struct Focuses {
    fields: [usize; 2],
    countries: Kept<u32, Watched>,
    picks: Kept<u32, Pick>,
    refunds: Kept<u32, (u64, u64)>,
    updated: Option<i32>,
}

pub(super) struct Refund {
    pub(super) country: u32,
    pub(super) sequence: i64,
    pub(super) amount: i64,
    pub(super) focus: PowerIdentity,
}

type Out<'a> = &'a mut dyn FnMut(u128, &[u8]);
type Changes<'a> = &'a mut dyn FnMut(u128, Option<&[u8]>);
type Records = [(u128, Vec<u8>)];

impl Focuses {
    pub(super) fn new(fields: [usize; 2]) -> Self {
        Self { fields, countries: Kept::new(), picks: Kept::new(), refunds: Kept::new(), updated: None }
    }

    pub(super) fn follow(&mut self, hour: i32, focus: &In<'_>) {
        if hour.rem_euclid(HOURS_PER_DAY) == 0 && self.updated != Some(hour) {
            let follows = self.updated == Some(hour - HOURS_PER_DAY);
            self.watch(|_, was| Watched { now: was.now, today: was.now, yesterday: was.today.filter(|_| follows) });
            self.updated = Some(hour);
        }
        if !focus.complete() {
            self.watch(|_, was| Watched { now: None, ..was });
            return;
        }
        let [current, continuous] = self.fields;
        let running = |slot: u32| Some(text_of(focus, current, slot)?.is_some() || text_of(focus, continuous, slot)?.is_some());
        if focus.whole || focus.moved {
            let rows: BTreeMap<u32, Option<bool>> = focus.rows().into_iter().map(|(slot, key)| (key as u32, running(slot))).collect();
            self.watch(|id, was| Watched { now: rows.get(&id).copied().unwrap_or(Some(false)), ..was });
            for (id, on) in rows {
                self.set(id, on);
            }
        } else if !focus.quiet() {
            for &(_, key) in focus.deleted() {
                self.set(key as u32, Some(false));
            }
            for (slot, key) in focus.touched() {
                self.set(key as u32, running(slot));
            }
        }
        if self.updated == Some(hour) {
            self.watch(|_, was| if was.now == Some(true) { Watched { today: was.now, ..was } } else { was });
        }
    }

    fn set(&mut self, id: u32, now: Option<bool>) {
        let was = self.countries.get(&id).copied().unwrap_or_default();
        if was.now != now {
            self.countries.insert(id, Watched { now, ..was });
        }
    }

    fn watch(&mut self, change: impl Fn(u32, Watched) -> Watched) {
        let changed: Vec<(u32, Watched)> = self.countries.iter().map(|(&id, &was)| (id, was, change(id, was))).filter(|(_, was, now)| was != now).map(|(id, _, now)| (id, now)).collect();
        for (id, now) in changed {
            self.countries.insert(id, now);
        }
    }

    pub(super) fn forget(&mut self) {
        self.watch(|_, _| Watched::default());
        self.updated = None;
    }

    pub(super) fn charged(&self, day: i32, mut countries: impl Iterator<Item = u32>) -> bool {
        let Some(updated) = self.updated else { return false };
        countries.any(|id| {
            self.countries.get(&id).is_some_and(|watched| match updated - day {
                0 => watched.today == Some(true),
                HOURS_PER_DAY => watched.yesterday == Some(true),
                _ => false,
            })
        })
    }

    pub(super) fn picked(&mut self, holder: u32, pick: Pick) {
        self.picks.insert(holder, pick);
    }

    pub(super) fn dropped(&mut self, holder: u32, focus: Id) -> Option<Pick> {
        self.picks.remove(&holder).filter(|pick| pick.focus == focus)
    }

    pub(super) fn refunds(&mut self, changes: &In<'_>, [epoch, currency, operation, amount, cause, identity]: [usize; 6]) -> Vec<Refund> {
        if !changes.complete() || changes.quiet() {
            return Vec::new();
        }
        let rows = if changes.whole || changes.moved { changes.rows() } else { changes.touched() };
        let is = |column: usize, row: u32, wanted: i64| changes.number(column, row) == Some(wanted);
        let mut found = Vec::new();
        for (row, key) in rows {
            if !is(cause, row, PowerCause::FocusRefund as i64) || !is(currency, row, PowerCurrency::Political as i64) || !is(operation, row, PowerOperation::Refund as i64) {
                continue;
            }
            let (country, sequence) = ((key >> 64) as u32, key as u64);
            let Some(mark) = changes.number(epoch, row).map(|epoch| (epoch as u64, sequence)) else { continue };
            if self.refunds.get(&country).is_some_and(|&seen| seen >= mark) {
                continue;
            }
            self.refunds.insert(country, mark);
            if let (Some(amount), Some(Ok(focus))) = (changes.number(amount, row).filter(|&raw| raw > 0), changes.opaque::<PowerIdentity>(identity, row)) {
                found.push(Refund { country, sequence: sequence as i64, amount, focus });
            }
        }
        found
    }

    pub(super) fn updated(&self) -> Option<i32> {
        self.updated
    }

    pub(super) fn resume(&mut self, updated: Option<i32>) {
        self.updated = updated;
    }

    pub(super) fn settle(&mut self) {
        self.countries.settle();
        self.picks.settle();
        self.refunds.settle();
    }

    pub(super) fn export(&self, [countries, picks, refunds]: [u8; 3], out: Out<'_>) -> bool {
        self.countries.export(countries, out, put_watched) && self.picks.export(picks, out, put_pick) && self.refunds.export(refunds, out, put_seen)
    }

    pub(super) fn import(&mut self, [countries, picks, refunds]: [u8; 3], records: &Records) -> Result<(), String> {
        self.countries.import(countries, records, watched_of)?;
        self.picks.import(picks, records, pick_of)?;
        self.refunds.import(refunds, records, seen_of)
    }

    pub(super) fn changed(&mut self, [countries, picks, refunds]: [u8; 3], out: Changes<'_>) -> bool {
        let watched = self.countries.changed(countries, out, put_watched);
        let picked = self.picks.changed(picks, out, put_pick);
        let refunded = self.refunds.changed(refunds, out, put_seen);
        watched && picked && refunded
    }

    pub(super) fn export_by_key(&self, [countries, picks, refunds]: [u8; 3], out: Out<'_>) -> bool {
        self.countries.export_by_key(countries, out, put_watched) && self.picks.export_by_key(picks, out, put_pick) && self.refunds.export_by_key(refunds, out, put_seen)
    }

    pub(super) fn import_by_key(&mut self, [countries, picks, refunds]: [u8; 3], records: &Records) -> Result<(), String> {
        self.countries.import_by_key(countries, records, watched_of)?;
        self.picks.import_by_key(picks, records, pick_of)?;
        self.refunds.import_by_key(refunds, records, seen_of)
    }

    pub(super) fn changed_by_key(&mut self, [countries, picks, refunds]: [u8; 3], out: Changes<'_>) -> bool {
        let watched = self.countries.changed_by_key(countries, out, put_watched);
        let picked = self.picks.changed_by_key(picks, out, put_pick);
        let refunded = self.refunds.changed_by_key(refunds, out, put_seen);
        watched && picked && refunded
    }
}
