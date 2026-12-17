
use crate::{fields, parser::Item};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Definition {
    pub days_to_prepare: i32,
    pub target_loc_key: String,
    pub success: Formula,
    pub refused: Option<String>,
    pub misreads: Vec<String>,
}

pub const STANDARD: [&str; 15] = [
    "strategic_bomber",
    "air_defence",
    "strength",
    "interception",
    "experience",
    "organisation",
    "anti_air",
    "recon",
    "intel",
    "radar",
    "air_agility",
    "air_superiority",
    "reliability",
    "resistance",
    "enemy_units",
];

pub(super) fn standard(folded: &[u8]) -> Option<&'static str> {
    STANDARD.into_iter().find(|name| name.as_bytes() == folded)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Formula {
    pub base: i64,
    pub modifiers: Vec<Modifier>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Modifier {
    pub name: String,
    pub weight: i64,
    pub reference: i64,
    pub start_weight: i64,
    pub start_reference: i64,
    pub custom: Vec<Item>,
}

impl Modifier {
    fn new(name: String) -> Self {
        Self {
            name,
            weight: 0,
            reference: 100_000,
            start_weight: 0,
            start_reference: 0,
            custom: Vec::new(),
        }
    }
}

pub(super) fn read(items: &[Item]) -> Definition {
    let mut out = Definition::default();
    if let Err(error) = read_into(items, &mut out) {
        out.refused = Some(error.to_string());
    }
    out
}

fn read_into(items: &[Item], out: &mut Definition) -> std::io::Result<()> {
    for item in items {
        match item
            .keyword()
            .map(crate::parser::Keyword::folded)
            .as_deref()
        {
            Some(b"days_to_prepare") => super::integer(&item.value, &mut out.days_to_prepare),
            Some(b"target_loc_key") => {
                out.target_loc_key = super::text(&item.value, "target_loc_key")?.to_owned()
            }
            Some(b"success_factors") => {
                for success in super::all(fields::block(&item.value, "success_factors")?, "success")
                {
                    for term in fields::block(success, "success_factors.success")? {
                        let name = fields::key_str(term, "success formula")?;
                        if term.keyword_is("base") {
                            super::fixed(&term.value, &mut out.success.base);
                            continue;
                        }
                        let class = term.keyword().and_then(|key| standard(&key.folded()));
                        let body = fields::block(&term.value, name)?;
                        if class.is_none()
                            && !body
                                .iter()
                                .filter(|field| field.keyword_is("formula"))
                                .filter_map(|field| field.value.items())
                                .flatten()
                                .any(|entry| entry.keyword_is("modifier"))
                        {
                            out.misreads.push(format!(
                                "success formula {name:?}: a custom modifier whose formula has no modifier is recorded as an error and dropped"
                            ));
                            continue;
                        }
                        let mut modifier = Modifier::new(class.unwrap_or(name).to_owned());
                        for field in body {
                            let slot = match field
                                .keyword()
                                .map(crate::parser::Keyword::folded)
                                .as_deref()
                            {
                                Some(b"weight") => &mut modifier.weight,
                                Some(b"reference") => &mut modifier.reference,
                                Some(b"start_weight") => &mut modifier.start_weight,
                                Some(b"start_reference") => &mut modifier.start_reference,
                                _ if class.is_some() => continue,
                                _ => {
                                    modifier.custom.push(field.clone());
                                    continue;
                                }
                            };
                            super::fixed(&field.value, slot);
                        }
                        out.success.modifiers.push(modifier);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
