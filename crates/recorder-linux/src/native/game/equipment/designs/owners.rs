use super::{Array, Block, DesignHistory, Game, Result, TableRows, tokens};
use crate::native::game::{COUNTRY, COUNTRY_PRODUCTION};
use engine_native::{
    ccountry, cgame_state,
    cproduction_status::{self, design_templates as template},
};
use replay_data::rows::DesignCountryTemplatesRow;
use std::collections::BTreeSet;

pub(super) struct Owners {
    links: Vec<u32>,
    slots: Vec<usize>,
}

impl Owners {
    pub(super) fn read(game: &Game, state: usize) -> Result<Self> {
        Ok(Self {
            links: tokens(game, game.array(state, cgame_state::COUNTRY_LINKS, 4)?)?,
            slots: game.slots(state, cgame_state::COUNTRIES)?,
        })
    }

    pub(super) fn resolve(&self, game: &Game, country: u32) -> Result<usize> {
        let &slot = self
            .links
            .get(country as usize)
            .ok_or("native design owner link missing")?;
        if slot == 0 {
            return Err("native design owner absent");
        }
        let &owner = self
            .slots
            .get(slot as usize)
            .ok_or("native design owner slot missing")?;
        game.check(owner, COUNTRY, "native design owner type mismatch")?;
        let current = game.field::<u32>(owner, ccountry::ID)?;
        if self.links.get(current as usize) != Some(&slot) {
            return Err("native design owner alias mismatch");
        }
        Ok(owner)
    }

    pub(super) fn production(&self, game: &Game, owner: usize) -> Result<usize> {
        let status = game.pointer(owner, COUNTRY_PRODUCTION)?;
        if game.pointer(status, cproduction_status::COUNTRY)? != owner {
            return Err("native design production owner mismatch");
        }
        Ok(status)
    }

    fn templates(
        &self,
        game: &Game,
        country: u32,
        owner: usize,
    ) -> Result<DesignCountryTemplatesRow> {
        let status = self.production(game, owner)?;
        let mut row = DesignCountryTemplatesRow {
            country,
            ..Default::default()
        };
        let templates = game.array(status, template::RECORDS, template::RECORD_STRIDE)?;
        for ordinal in 0..templates.count {
            let at = templates
                .element(ordinal, template::RECORD_STRIDE)
                .ok_or("invalid native design template")?;
            let body = Block::<{ template::RECORD_STRIDE }>::read(game, at)?;
            row.uses.push(body.field(template::USES)?);
            row.factors.push(body.field(template::FACTOR)?);
            let types = Array::from_header(body.field(template::EQUIPMENT)?, 4)
                .ok_or("invalid native design template equipment")?;
            row.equipment.push(tokens(game, types)?);
        }
        Ok(row)
    }

    pub(super) fn table(&self, game: &Game, designs: &DesignHistory) -> TableRows {
        let creators = designs
            .definitions
            .iter()
            .map(|row| row.creator_link)
            .collect::<BTreeSet<_>>();
        let mut rows = Vec::with_capacity(creators.len());
        for country in creators {
            let owner = self.resolve(game, country);
            let data = owner.and_then(|owner| self.templates(game, country, owner));
            rows.push(data.unwrap_or_else(|_| DesignCountryTemplatesRow {
                country,
                failure: if owner.is_err() { 1 } else { 2 },
                ..Default::default()
            }));
        }
        TableRows::DesignCountryTemplates(rows)
    }
}
