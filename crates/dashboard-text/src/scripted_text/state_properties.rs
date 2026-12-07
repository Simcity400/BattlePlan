use super::*;

fn recorded<T: TableSchema>(frame: HourFrame<'_>, mask: u64) -> Result<Rowset<'_, T::Row>, String> {
    frame.complete::<T>(mask).map_err(|why| why.to_string())
}

impl ScriptedText<'_> {
    pub(super) fn state_occupied(&self, id: u32) -> Result<Object, String> {
        self.world()?
            .table_fresh(tables::StateResistance::ID)
            .map_err(|why| why.to_string())?;
        let row = keyed(
            &recorded::<tables::StateResistance>(self.frame, RESISTANCE)?,
            u128::from(id),
        )?
        .ok_or_else(|| format!("Occupied: state resistance lacks state {id}"))?;
        let country = if row.country == 0 {
            0
        } else {
            self.scopes
                .slot(row.country)
                .ok_or_else(|| format!("Occupied: country {} is unresolved", row.country))?
        };
        Ok(Object::Country(country))
    }

    pub(super) fn state_continent(&self, id: u32) -> Result<String, String> {
        let row = keyed(&recorded::<tables::States>(self.frame, STATE)?, u128::from(id))?
            .ok_or_else(|| format!("GetContinent: States lacks state {id}"))?;
        let token = row
            .continent
            .require("GetContinent: continent of states")?
            .ok_or("GetContinent: continent capture unavailable")?;
        if token == 0 {
            return Ok(String::new());
        }
        let literal = spelled(&recorded::<tables::LexicalTokens>(self.frame, 0)?, token)?
            .ok_or("GetContinent: continent token has no recorded spelling")?;
        let key =
            std::str::from_utf8(literal).map_err(|_| "GetContinent: continent name is not UTF-8")?;
        let controller = if row.controller == 0 {
            0
        } else {
            self.scopes
                .slot(row.controller)
                .ok_or("GetContinent: controller is unresolved")?
        };
        let tag = content_reader_country_names::country_names::original_or_own_tag_in(
            &self.frame,
            controller,
        )?;
        let prefixed = format!("{tag}_{key}");
        self.localise(if self.localisation.get(&prefixed).is_some() {
            &prefixed
        } else {
            key
        })
    }

    fn best_victory_point_index(&self, members: &[u32]) -> Result<i32, String> {
        const VICTORY_POINTS: u64 = mask::<ProvinceRow>(&["victory_points"]);
        let provinces = recorded::<tables::Provinces>(self.frame, VICTORY_POINTS)?;
        let mut best: Option<(usize, i32)> = None;
        for (at, &province) in members.iter().enumerate() {
            let points = keyed(&provinces, u128::from(province))?
                .ok_or_else(|| format!("GetCapitalVictoryPointName: Provinces lacks province {province} of the state"))?
                .victory_points;
            if points > 0 && best.is_none_or(|(_, held)| points > held) {
                best = Some((at, points));
            }
        }
        Ok(best.map_or(-1, |(at, _)| i32::try_from(at).unwrap_or(i32::MAX)))
    }

    pub(super) fn state_capital_victory_point_name(&self, id: u32) -> Result<String, String> {
        let row = keyed(&recorded::<tables::States>(self.frame, STATE)?, u128::from(id))?
            .ok_or_else(|| format!("GetCapitalVictoryPointName: States lacks state {id}"))?;
        let world = self.world()?;
        let members = world.state_order(id).map_err(|why| why.to_string())?;
        let index = match row.best_vp_index {
            replay_data::rows::Recorded::Value(Some(index)) => index,
            _ => self.best_victory_point_index(members)?,
        };
        let province = members
            .get(index.max(0) as usize)
            .ok_or("GetCapitalVictoryPointName: cached province index is outside the state")?;
        let text = self.province_display_name(*province)?;
        if text.is_empty() {
            self.state_name(id)
        } else {
            Ok(text)
        }
    }
}
