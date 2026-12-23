use std::collections::{BTreeSet, HashMap};

use dataset::fold::{self, In};
use dataset::handover::{self, Kept, Scalars};
use game_model::casualties::{Counter, Identity, Lifetime};
use replay_data::rows::TableId;
use widget_data::model::{CodecError, Reader, Writer};

use crate::casualty_totals::{Totals, one_record};

pub const STATE: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Life {
    pub taken: Option<(i64, i64)>,
    pub living: bool,
    pub lower: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub dealt: Option<i128>,
    pub taken: Option<i128>,
}

pub(crate) struct BranchLives {
    columns: [usize; 2],
    lives: Kept<u128, Life>,
    flagged: Kept<Identity, ()>,
    dark: bool,
    by_identity: HashMap<Identity, BTreeSet<u128>>,
    by_pair: HashMap<(Identity, Identity), Vec<u128>>,
    told: Scalars,
}

fn put_life(life: &Life, w: &mut Writer) {
    w.opt(&life.taken, |w, &(a, b)| {
        w.i64(a);
        w.i64(b);
    });
    w.bool(life.living);
    w.bool(life.lower);
}

fn life_of(r: &mut Reader<'_>) -> Result<Life, CodecError> {
    Ok(Life { taken: r.opt(|r| Ok((r.i64()?, r.i64()?)))?, living: r.bool()?, lower: r.bool()? })
}

fn add(sum: Option<i128>, more: Option<i64>) -> Option<i128> {
    sum.zip(more).and_then(|(sum, more)| sum.checked_add(i128::from(more)))
}

impl Default for BranchLives {
    fn default() -> Self {
        Self::new()
    }
}

impl BranchLives {
    pub fn new() -> Self {
        Self {
            columns: [fold::column(TableId::CasualtyLifetimes, "taken_a"), fold::column(TableId::CasualtyLifetimes, "taken_b")],
            lives: Kept::new(),
            flagged: Kept::new(),
            dark: false,
            by_identity: HashMap::new(),
            by_pair: HashMap::new(),
            told: Scalars::default(),
        }
    }

    pub fn parts(first: u8) -> [u8; 3] {
        [first, first + 1, first + 2]
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.u8(STATE);
            w.bool(self.dark);
        })
    }

    fn index(&mut self, key: u128) {
        let life = Lifetime::of(key);
        for id in [life.a, life.b] {
            self.by_identity.entry(id).or_default().insert(key);
        }
        let pair = if life.a <= life.b { (life.a, life.b) } else { (life.b, life.a) };
        self.by_pair.entry(pair).or_default().push(key);
    }

    fn set(&mut self, key: u128, life: Life, dirty: &mut BTreeSet<Identity>) {
        if self.lives.get(&key) == Some(&life) {
            return;
        }
        if self.lives.insert(key, life).is_none() {
            self.index(key);
        }
        let ends = Lifetime::of(key);
        dirty.extend([ends.a, ends.b]);
    }

    pub fn dark(&mut self) {
        self.dark = true;
    }

    pub(crate) fn update_pairs(&mut self, input: &In<'_>, reload: bool) -> (BTreeSet<(Identity, Identity)>, bool) {
        let mut pairs = BTreeSet::new();
        let mut lower_changed = false;
        let [first, second] = self.columns;
        let taken = |slot: u32| input.number(first, slot).zip(input.number(second, slot));
        let mut record = |this: &mut Self, key: u128, life: Life| {
            if let Some(&prev) = this.lives.get(&key) {
                if prev == life {
                    return;
                }
                if prev.lower != life.lower {
                    lower_changed = true;
                }
            } else {
                if life.lower {
                    lower_changed = true;
                }
                this.index(key);
            }
            this.lives.insert(key, life);
            let ends = Lifetime::of(key);
            let pair = if ends.a <= ends.b { (ends.a, ends.b) } else { (ends.b, ends.a) };
            pairs.insert(pair);
        };
        if reload {
            let present: HashMap<u128, Option<(i64, i64)>> = input.rows().into_iter().map(|(slot, key)| (key, taken(slot))).collect();
            let lost = self.dark;
            let ended: Vec<(u128, Life)> = self.lives.iter().filter(|(key, life)| life.living && !present.contains_key(key)).map(|(&key, &life)| (key, life)).collect();
            for (key, life) in ended {
                record(self, key, Life { living: false, lower: life.lower || lost, ..life });
            }
            for (key, taken) in present {
                record(self, key, Life { taken, living: true, lower: false });
            }
            self.dark = false;
            return (pairs, lower_changed);
        }
        if input.quiet() {
            return (pairs, lower_changed);
        }
        for &(_, key) in input.deleted() {
            if let Some(&life) = self.lives.get(&key).filter(|life| life.living) {
                record(self, key, Life { living: false, ..life });
            }
        }
        for (slot, key) in input.touched() {
            record(self, key, Life { taken: taken(slot), living: true, lower: false });
        }
        (pairs, lower_changed)
    }

    pub(crate) fn pair_sums(&self, a: Identity, b: Identity) -> Option<(game_model::casualties::PairSum, game_model::casualties::PairSum)> {
        let pair = if a <= b { (a, b) } else { (b, a) };
        let keys = self.by_pair.get(&pair)?;
        if keys.is_empty() {
            return None;
        }
        let incomplete = self.partial(a) || self.partial(b);
        let mut a_to_b = game_model::casualties::PairSum { dealt: Some(0), incomplete };
        let mut b_to_a = game_model::casualties::PairSum { dealt: Some(0), incomplete };
        for &key in keys {
            let Some(life) = self.lives.get(&key) else { continue };
            let ends = Lifetime::of(key);
            let (dealt_ab, dealt_ba) = match life.taken {
                Some((taken_a, taken_b)) if ends.a == a => (Some(taken_b), Some(taken_a)),
                Some((taken_a, taken_b)) => (Some(taken_a), Some(taken_b)),
                None => (None, None),
            };
            a_to_b.dealt = add(a_to_b.dealt, dealt_ab);
            b_to_a.dealt = add(b_to_a.dealt, dealt_ba);
        }
        Some((a_to_b, b_to_a))
    }

    pub fn update(&mut self, input: &In<'_>, reload: bool) -> BTreeSet<Identity> {
        let mut dirty = BTreeSet::new();
        let [first, second] = self.columns;
        let taken = |slot: u32| input.number(first, slot).zip(input.number(second, slot));
        if reload {
            let present: HashMap<u128, Option<(i64, i64)>> = input.rows().into_iter().map(|(slot, key)| (key, taken(slot))).collect();
            let lost = self.dark;
            let ended: Vec<(u128, Life)> = self.lives.iter().filter(|(key, life)| life.living && !present.contains_key(key)).map(|(&key, &life)| (key, life)).collect();
            for (key, life) in ended {
                self.set(key, Life { living: false, lower: life.lower || lost, ..life }, &mut dirty);
            }
            for (key, taken) in present {
                self.set(key, Life { taken, living: true, lower: false }, &mut dirty);
            }
            self.dark = false;
            return dirty;
        }
        if input.quiet() {
            return dirty;
        }
        for &(_, key) in input.deleted() {
            if let Some(&life) = self.lives.get(&key).filter(|life| life.living) {
                self.set(key, Life { living: false, ..life }, &mut dirty);
            }
        }
        for (slot, key) in input.touched() {
            self.set(key, Life { taken: taken(slot), living: true, lower: false }, &mut dirty);
        }
        dirty
    }

    pub fn flag(&mut self, totals: &Totals, ids: impl IntoIterator<Item = Identity>) -> BTreeSet<Identity> {
        let mut dirty = BTreeSet::new();
        for id in ids.into_iter().filter(|&id| totals.partial(id)) {
            if self.flagged.insert(id, ()).is_none() {
                dirty.insert(id);
            }
        }
        dirty
    }

    pub fn holds(&self, id: Identity) -> bool {
        self.by_identity.contains_key(&id)
    }

    pub fn identities(&self) -> impl Iterator<Item = Identity> + '_ {
        self.by_identity.keys().copied()
    }

    pub fn partial(&self, id: Identity) -> bool {
        self.flagged.contains_key(&id) || self.by_identity.get(&id).is_some_and(|keys| keys.iter().any(|key| self.lives.get(key).is_some_and(|life| life.lower)))
    }

    pub fn sum(&self, id: Identity) -> Option<Sum> {
        let keys = self.by_identity.get(&id)?;
        let mut sum = Sum { dealt: Some(0), taken: Some(0) };
        for key in keys {
            let Some(life) = self.lives.get(key) else { continue };
            let first = Lifetime::of(*key).a == id;
            let (taken, dealt) = match life.taken {
                Some((a, b)) if first => (Some(a), Some(b)),
                Some((a, b)) => (Some(b), Some(a)),
                None => (None, None),
            };
            sum = Sum { dealt: add(sum.dealt, dealt), taken: add(sum.taken, taken) };
        }
        Some(sum)
    }

    pub fn counters(&self) -> Vec<Counter> {
        self.lives
            .iter()
            .map(|(&key, life)| {
                let ends = Lifetime::of(key);
                Counter { a: ends.a, b: ends.b, taken: life.taken }
            })
            .collect()
    }

    pub fn settle(&mut self) {
        self.lives.settle();
        self.flagged.settle();
    }

    pub fn export(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let [fields, lives, flagged] = Self::parts(first);
        out(handover::key(fields, 0), self.scalars().as_slice());
        self.lives.export(lives, out, put_life) && self.flagged.export(flagged, out, |_, _| {})
    }

    pub fn import(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let [fields, lives, flagged] = Self::parts(first);
        self.dark = one_record(records, fields, "casualty lifetimes' fields", |r| match r.u8()? {
            STATE => r.bool(),
            _ => Err(CodecError::BadNumber),
        })
        .map_err(|why| format!("{why}: the earlier session kept its casualties in an older form that did not carry them across a load"))?;
        self.told.import();
        self.lives.import(lives, records, life_of)?;
        self.flagged.import(flagged, records, |_| Ok(()))?;
        self.by_identity.clear();
        self.by_pair.clear();
        let keys: Vec<u128> = self.lives.keys().copied().collect();
        for key in keys {
            self.index(key);
        }
        Ok(())
    }

    pub fn changed(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let [fields, lives, flagged] = Self::parts(first);
        let scalars = self.told.changed(handover::key(fields, 0), self.scalars(), out);
        let lives = self.lives.changed(lives, out, put_life);
        let flagged = self.flagged.changed(flagged, out, |_, _| {});
        scalars && lives && flagged
    }
}
