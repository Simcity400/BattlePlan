
use super::*;
use replay_data::rows::{AirWingRow, tables};

const WING_NAME: u64 = mask::<AirWingRow>(&["name"]);

#[cfg(test)]
mod tests;

impl Renderer<'_, '_, '_> {
    pub(super) fn project_name(&self, owner: u32, id: u32) -> Result<String, String> {
        let world = self.context.world()?;
        let row = world.project(owner, id).map_err(|why| why.to_string())?;
        let token = world
            .token(row.definition_id)
            .map_err(|why| why.to_string())?
            .ok_or("lexical tokens lacks project definition")?;
        let token = std::str::from_utf8(token).map_err(|_| "project definition is not UTF-8")?;
        let cached = self.context.text.content().effects()?;
        let database = cached
            .characters
            .special_projects
            .as_ref()
            .map_err(Clone::clone)?;
        if let Some(why) = &database.unsettled {
            return Err(why.clone());
        }
        let definition = database
            .projects
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(token))
            .map(|(_, definition)| definition)
            .ok_or_else(|| format!("special-project content lacks {token}"))?;
        if let Some(why) = &definition.refusal {
            return Err(why.clone());
        }
        let key = definition
            .name
            .as_deref()
            .filter(|key| !key.is_empty())
            .unwrap_or(token);
        let country = world
            .slot(owner)
            .ok_or("country links lacks project owner")?;
        let tagged = format!("{}_{key}", self.tag(country)?);
        let key = if self.context.localisation.get(&tagged).is_some() {
            &tagged
        } else {
            key
        };
        self.localised(
            key.as_bytes(),
            &[],
            self.fresh_country_state_scope(country, 0)?,
            true,
        )
    }

    pub(super) fn unit_name(&self, reference: u64) -> Result<String, String> {
        if let Ok(wings) = self.tables().complete::<tables::AirWings>(WING_NAME)
            && let Some(wing) = keyed(&wings, u128::from(reference))?
        {
            let bytes = match &wing.name {
                replay_data::rows::Recorded::Value(Some(bytes)) => bytes.as_slice(),
                replay_data::rows::Recorded::Value(None) => {
                    return Err(format!(
                        "air wings UNIT {reference:#x} stored name unavailable: guarded read or name arena refusal"
                    ));
                }
                replay_data::rows::Recorded::NotRecorded => {
                    let bytes = self
                        .context
                        .world()?
                        .raid_wing_name(reference)
                        .map_err(|why| why.to_string())?;
                    return crate::scripted_text::stored_text(
                        self.context.localisation,
                        self.context.text.recorded_language(),
                        &bytes,
                        "raid wing name",
                    );
                }
            };
            return crate::scripted_text::stored_text(
                self.context.localisation,
                self.context.text.recorded_language(),
                bytes,
                "air wing name",
            );
        }
        let world = self.context.world()?;
        let divisions = match world.tables().complete::<tables::Divisions>(0) {
            Ok(rows) => rows,
            Err(why) => {
                if let Ok(bytes) = world.raid_wing_name(reference) {
                    return crate::scripted_text::stored_text(
                        self.context.localisation,
                        self.context.text.recorded_language(),
                        &bytes,
                        "raid wing name",
                    );
                }
                return Err(why.to_string());
            }
        };
        if !divisions.contains(u128::from(reference)) {
            let bytes = world
                .raid_wing_name(reference)
                .map_err(|why| format!("Divisions lacks UNIT {reference:#x}; {why}"))?;
            return crate::scripted_text::stored_text(
                self.context.localisation,
                self.context.text.recorded_language(),
                &bytes,
                "raid wing name",
            );
        }
        crate::unit_names::army_name(
            &*world
                .unit_status(reference)
                .map_err(|why| why.to_string())?,
            self.context.localisation,
            self.context.text.recorded_language(),
            || {
                let cached = self.context.text.content().effects()?;
                self.withheld_whole("division name groups")?;
                self.context
                    .content
                    .division_names
                    .or(cached.division_names.as_ref())
                    .ok_or_else(|| self.content_gap("division name groups"))
            },
        )
    }

}
