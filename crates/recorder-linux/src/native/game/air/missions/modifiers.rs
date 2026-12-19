use super::{
    BTreeMap, BTreeSet, Block, COUNTRY, Game, Registered, Result, Rva, SORTIE_MODIFIER_KEY, Site,
    TableRows, ccountry, cgame_state, modifier_accumulator,
};
use crate::native::game::modifiers::COUNTRY_MODIFIERS;
use replay_data::rows::AirSortieModifierRow as Modifier;

// The native lock_air_eff and lock_air_det commands update two adjacent arrays.
const EFFICIENCY_OVERRIDES: Rva = Rva(0x45a1738);
const DETECTION_OVERRIDES: Rva = Rva(0x45a1750);
const OVERRIDE_STRIDE: usize = 16;
const REGION_MODIFIERS: usize = 0x50;

impl Game {
    pub(super) fn sortie_modifiers(
        &self,
        state: usize,
        registrations: &[Registered<'_>],
        bases: &BTreeMap<u64, Site>,
    ) -> Result<TableRows> {
        let mut rows = Vec::new();
        self.sortie_overrides(
            EFFICIENCY_OVERRIDES,
            Modifier::EFFICIENCY_OVERRIDE,
            &mut rows,
        )?;
        let first = rows.len();
        let detection =
            self.sortie_overrides(DETECTION_OVERRIDES, Modifier::DETECTION_OVERRIDE, &mut rows);
        if detection.is_err() {
            rows.truncate(first);
        }
        rows.push(Modifier {
            scope: Modifier::DETECTION_OVERRIDE_STATUS,
            subject: 0,
            region: 0,
            raw: i64::from(detection.is_ok()),
        });
        let mut countries = BTreeSet::new();
        let mut weather = BTreeSet::new();
        for registration in registrations {
            if bases.contains_key(&registration.wing.air_base) {
                countries.insert(registration.effective);
                if let Some(region) = registration.wing.mission_region {
                    weather.insert(region);
                }
            }
        }
        let regions = self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let forecast = self.weather_regions(state)?;
        if weather.contains(&0) || weather.last().is_some_and(|&id| id >= forecast.count) {
            return Err("native sortie region missing from weather roster");
        }
        for region in 1..forecast.count {
            let value = self
                .weather_modifiers(forecast, region)
                .and_then(|pointer| {
                    self.sortie_operand(&mut rows, Modifier::WEATHER, 0, region, pointer)
                });
            if weather.contains(&region) {
                value?;
            }
            rows.push(Modifier {
                scope: Modifier::MENU_MODIFIERS_STATUS,
                subject: 0,
                region,
                raw: i64::from(value.is_ok()),
            });
        }
        let roster = self.array(state, cgame_state::COUNTRIES, 8)?;
        for (slot, country) in self.read_slots(roster)?.into_iter().enumerate().skip(1) {
            if country == 0 {
                continue;
            }
            let subject = slot as u32;
            self.check(
                country,
                COUNTRY,
                "native sortie modifier country type mismatch",
            )?;
            if self.field::<i32>(country, ccountry::ID)? <= 0 {
                continue;
            }
            let start = rows.len();
            let result = self
                .sortie_operand(
                    &mut rows,
                    Modifier::COUNTRY,
                    subject,
                    0,
                    country + COUNTRY_MODIFIERS,
                )
                .and_then(|()| {
                    self.region_modifiers(country, regions, |region, object| {
                        self.sortie_operand(
                            &mut rows,
                            Modifier::COUNTRY_REGION,
                            subject,
                            region,
                            object + REGION_MODIFIERS,
                        )
                    })
                });
            if countries.remove(&subject) {
                result?;
            }
            if result.is_err() {
                rows.truncate(start);
            }
            rows.push(Modifier {
                scope: Modifier::MENU_MODIFIERS_STATUS,
                subject,
                region: 0,
                raw: i64::from(result.is_ok()),
            });
        }
        if !countries.is_empty() {
            return Err("native sortie modifier owner missing");
        }
        rows.sort_unstable_by_key(|row| (row.scope, row.subject, row.region));
        Ok(TableRows::AirSortieModifiers(rows))
    }

    fn sortie_operand(
        &self,
        rows: &mut Vec<Modifier>,
        scope: u8,
        subject: u32,
        region: u32,
        pointer: usize,
    ) -> Result<()> {
        let raw = modifier_accumulator::lookup_at(self, pointer, SORTIE_MODIFIER_KEY)?.raw;
        if raw != 0 {
            rows.push(Modifier {
                scope,
                subject,
                region,
                raw,
            });
        }
        Ok(())
    }

    fn sortie_overrides(&self, site: Rva, scope: u8, rows: &mut Vec<Modifier>) -> Result<()> {
        let overrides = self.array(self.site(site)?, 0, OVERRIDE_STRIDE)?;
        let mut seen = BTreeSet::new();
        for ordinal in 0..overrides.count {
            let pointer = overrides
                .element(ordinal, OVERRIDE_STRIDE)
                .ok_or("invalid native sortie override slot")?;
            let entry = Block::<OVERRIDE_STRIDE>::read(self, pointer)?;
            let subject = entry.field(0)?;
            if !seen.insert(subject) {
                return Err("duplicate native sortie override");
            }
            rows.push(Modifier {
                scope,
                subject,
                region: 0,
                raw: entry.field(8)?,
            });
        }
        Ok(())
    }
}
