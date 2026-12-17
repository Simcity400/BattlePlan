use super::*;

impl Renderer<'_, '_, '_> {
    pub(in crate::effect_description) fn char_peace(
        &self,
        item: &Item,
        scopes: Scopes,
        conference: bool,
    ) -> Result<String, String> {
        if let Some(key) = field(children(item), "tooltip")
            .and_then(|item| item.value.read_string())
            .filter(|key| !key.is_empty())
        {
            return self.line(key, &[], scopes, true);
        }
        let operand = item
            .value
            .scalar()
            .or_else(|| field(children(item), "tag").and_then(|item| item.value.scalar()));
        let country = match operand {
            Some(operand) => self
                .evaluator()?
                .scoped_country(operand, scopes)
                .map_err(|why| why.to_string())?,
            None => match scopes.this {
                Scope::Country(country) | Scope::CountryLeader { country, .. } if country > 0 => {
                    Some(country)
                }
                _ => None,
            },
        };
        let Some(country) = country else {
            return Ok(String::new());
        };
        let name = self.country_name(country, false)?;
        self.char_native_line(
            if conference {
                b"EFFECT_START_PEACE_CONFERENCE_WITH"
            } else {
                b"EFFECT_WHITE_PEACE_WITH"
            },
            &[("COUNTRY", Argument::Text(&name))],
            scopes,
            true,
        )
    }
}
