use crate::hour::Held;
use game_naval::factors::Factors;
use naval_setup::setup::Harm;
use replay_data::rows::{NavalCombatShipRow, NavalShipModifierSource, tables};
use replay_derive::naval_mission_derive::fuel_fraction;
use std::collections::{BTreeMap, BTreeSet};

const COUNTRY: u8 = 0;
const MEDALS: u8 = 3;
const DAMAGE: u8 = 11;
const SUBMARINE: u64 = 1 << 7;
const HEADQUARTERS: std::ops::RangeInclusive<u8> = 12..=15;

pub type Bonuses = BTreeMap<String, BTreeMap<String, i64>>;

type Terms = Vec<(u32, i64)>;
type Damage = ([i64; 5], Vec<(u32, Terms)>);

#[derive(Debug, Default)]
pub struct Sources {
    countries: BTreeMap<(u8, u32), Terms>,
    headquarters: BTreeMap<u32, BTreeSet<u32>>,
    commanders: [Option<u64>; 2],
    damage: BTreeMap<u64, Damage>,
    medals: BTreeMap<u64, Terms>,
    fuel: BTreeMap<u64, i64>,
    pub submarines: BTreeSet<u64>,
}

impl Sources {
    pub fn of(rows: &[NavalCombatShipRow], combat: u64) -> Self {
        let mut sources = Self::default();
        sources.add(rows, combat);
        sources
    }

    pub fn merge(&mut self, later: Self) {
        for (country, terms) in later.countries {
            self.countries.entry(country).or_insert(terms);
        }
        for (country, posts) in later.headquarters {
            self.headquarters.entry(country).or_default().extend(posts);
        }
        self.submarines.extend(later.submarines);
        for (ship, damage) in later.damage {
            self.damage.entry(ship).or_insert(damage);
        }
        for (ship, medals) in later.medals {
            self.medals.entry(ship).or_insert(medals);
        }
        for (ship, fuel) in later.fuel {
            self.fuel.entry(ship).or_insert(fuel);
        }
        for (held, more) in self.commanders.iter_mut().zip(later.commanders) {
            *held = held.or(more);
        }
    }

    fn add(&mut self, rows: &[NavalCombatShipRow], combat: u64) {
        for row in rows.iter().filter(|row| row.combat == combat && row.live_ship != 0) {
            if row.formation_flags & SUBMARINE != 0 {
                self.submarines.insert(row.ship);
            }
            let context = &row.weapon_context;
            let [fuel, requested] = context.fuel;
            self.fuel.entry(row.ship).or_insert_with(|| fuel_fraction(fuel, requested));
            if let Some(commander) = self.commanders.get_mut(usize::from(row.side)) {
                *commander = commander.or((context.commander != 0).then_some(context.commander));
            }
            let terms = |source: &NavalShipModifierSource| source.terms.iter().map(|term| (term.key, term.raw)).collect();
            if let Some(country) = context.sources.iter().find(|source| source.scope == COUNTRY) {
                self.countries.entry((row.side, context.country)).or_insert_with(|| terms(country));
            }
            let broken = context.sources.iter().filter(|source| source.scope == DAMAGE);
            let broken: Vec<_> = broken.map(|source| (u32::try_from(source.weights[0]).unwrap_or(0), terms(source))).collect();
            self.damage.entry(row.ship).or_insert((context.weapon_bases, broken));
            let medals = context.sources.iter().filter(|source| source.scope == MEDALS).flat_map(terms);
            self.medals.entry(row.ship).or_insert_with(|| medals.collect());
            let posts = context.sources.iter().filter(|source| HEADQUARTERS.contains(&source.scope));
            let posts: Vec<u32> = posts.filter_map(|source| u32::try_from(source.reference >> 32).ok()).collect();
            self.headquarters.entry(context.country).or_default().extend(posts);
        }
    }

    pub fn commander(&self, side: usize) -> Option<u64> {
        self.commanders[side]
    }

    pub fn fuel(&self, ship: u64) -> Option<i64> {
        self.fuel.get(&ship).copied()
    }

    pub fn headquarters(&self, held: &Held<'_>, slot: u32) -> BTreeSet<u32> {
        self.headquarters.iter().filter(|(country, _)| held.slot(**country) == Some(slot)).flat_map(|(_, posts)| posts).copied().collect()
    }

    pub fn harm(&self, held: &Held<'_>, ship: u64) -> Option<Harm> {
        let (attack, broken) = self.damage.get(&ship).filter(|(_, broken)| !broken.is_empty())?;
        let parts = broken.iter().map(|(hits, terms)| (*hits, terms.iter().filter_map(|&(key, value)| Some((named(held, key)?, value))).collect()));
        Some(Harm { attack: *attack, parts: parts.collect() })
    }

    pub fn medals(&self, held: &Held<'_>, ship: u64) -> BTreeMap<String, i64> {
        let mut sum = Factors::default();
        for &(key, value) in self.medals.get(&ship).into_iter().flatten() {
            if let Some(factor) = named(held, key).and_then(|name| Factors::named(&name)) {
                sum[factor] += value;
            }
        }
        sum.iter().map(|(factor, value)| (factor.name().to_owned(), value)).collect()
    }

    pub fn bonuses(&self, held: &Held<'_>, side: u8) -> Bonuses {
        let countries = self.countries.iter().filter(|((at, _), _)| *at == side);
        let told = countries.filter_map(|((_, country), terms)| {
            let tag = held.slot(*country).and_then(|slot| held.tag(slot))?;
            Some((tag, terms.iter().filter_map(|&(key, value)| Some((named(held, key)?, value))).collect()))
        });
        told.collect()
    }
}

fn named(held: &Held<'_>, key: u32) -> Option<String> {
    held.row::<tables::ModifierDefinitions>(u128::from(key)).and_then(|row| held.token(row.token))
}
