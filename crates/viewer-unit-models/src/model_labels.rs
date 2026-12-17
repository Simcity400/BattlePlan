
use content_reader_localisation::localisation::Localisation;
use replay_data::{country_flags, rows::VariantDefinitionRow, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::collections::{BTreeMap, BTreeSet};
use dashboard_text::table_access::{Available, rows};

use super::model_selection::EquipmentModel;

pub const DEFAULT_MODEL_KEY: &[u8] = b"USE_DEFAULT_MODEL";

pub type Label = Result<Vec<u8>, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Country {
    tag: Vec<u8>,
    original: Result<Vec<u8>, String>,
}

pub struct Labels<'a> {
    localisation: &'a Localisation,
    countries: BTreeMap<u32, Country>,
    unavailable: Option<String>,
    dynamic: Result<&'a BTreeSet<String>, String>,
}

impl<'a> Labels<'a> {
    pub fn read(
        frame: &DecodedFrame,
        localisation: &'a Localisation,
        dynamic: Result<&'a BTreeSet<String>, String>,
    ) -> Self {
        let mut labels = Self {
            localisation,
            countries: BTreeMap::new(),
            unavailable: None,
            dynamic,
        };
        let read = || -> Result<BTreeMap<u32, Country>, String> {
            let countries = frame
                .complete::<tables::Countries>()
                .map_err(|error| error.to_string())?;
            let appearance: BTreeMap<u32, _> = match rows::<tables::CountryAppearance>(frame)
                .map_err(|error| error.to_string())?
            {
                Available::Complete(rows) | Available::Truncated { rows, .. } => {
                    rows.iter().map(|row| (row.country, row)).collect()
                }
                Available::Unavailable { reason } => {
                    return Err(format!("CountryAppearance unavailable: {reason}"));
                }
                Available::NotRecorded { mode } => {
                    return Err(format!(
                        "CountryAppearance is not recorded in a {mode} recording"
                    ));
                }
            };
            Ok(countries
                .iter()
                .map(|country| {
                    let original = appearance
                        .get(&country.id)
                        .ok_or_else(|| format!("country {} has no appearance row", country.id))
                        .and_then(|row| country_flags::original_tag(country, row))
                        .map(|tag| tag.as_bytes().to_vec());
                    (
                        country.id,
                        Country {
                            tag: country.tag.clone(),
                            original,
                        },
                    )
                })
                .collect())
        };
        match read() {
            Ok(countries) => labels.countries = countries,
            Err(reason) => labels.unavailable = Some(reason),
        }
        labels
    }

    pub(crate) fn operands(&self) -> (&BTreeMap<u32, Country>, Option<&String>) {
        (&self.countries, self.unavailable.as_ref())
    }

    fn localise(&self, key: &[u8]) -> Label {
        self.localisation
            .localise_bytes(key, &[])
            .map_err(|error| error.to_string())
    }

    pub fn default_label(&self) -> Label {
        self.localise(DEFAULT_MODEL_KEY)
    }

    pub fn archetype(&self, equipment: &EquipmentModel<'_>) -> Label {
        self.localise(equipment.archetype.as_bytes())
    }

    pub fn subunit(&self, viewing: u32, key: &str) -> Label {
        self.prefixed(viewing, key.as_bytes())
    }

    fn prefixed(&self, country: u32, key: &[u8]) -> Label {
        let tag: &[u8] = if country == 0 {
            &[]
        } else {
            &self.country(country)?.tag
        };
        self.prefixed_tag(tag, key)
    }

    fn prefixed_tag(&self, tag: &[u8], key: &[u8]) -> Label {
        let mut prefixed = tag.to_vec();
        prefixed.push(b'_');
        prefixed.extend_from_slice(key);
        let defined = std::str::from_utf8(&prefixed)
            .ok()
            .is_some_and(|text| self.localisation.get(text).is_some());
        self.localise(if defined { &prefixed } else { key })
    }

    fn country(&self, reference: u32) -> Result<&Country, String> {
        if let Some(reason) = &self.unavailable {
            return Err(format!("model labels: {reason}"));
        }
        self.countries
            .get(&reference)
            .ok_or_else(|| format!("model labels: country {reference} has no Countries row"))
    }

    pub fn display(&self, variant: &VariantDefinitionRow, equipment_name: &str) -> Label {
        let mut label = if variant.display_name.is_empty() {
            let tag = if (variant.origin_link as i32) > 0 {
                self.country(variant.origin_link)?.tag.clone()
            } else if variant.creator_link == 0 {
                Vec::new()
            } else {
                let creator = self.country(variant.creator_link)?;
                let dynamic = self.dynamic.as_ref().map_err(Clone::clone)?;
                if dynamic.contains(String::from_utf8_lossy(&creator.tag).as_ref()) {
                    creator.original.clone()?
                } else {
                    creator.tag.clone()
                }
            };
            self.prefixed_tag(&tag, equipment_name.as_bytes())?
        } else {
            variant.display_name.clone()
        };
        if variant.append_variant_name != 0 && !variant.variant_name.is_empty() {
            label.push(b' ');
            label.extend_from_slice(&variant.variant_name);
        }
        Ok(label)
    }

    pub fn variant(
        &self,
        variant: &VariantDefinitionRow,
        equipment_name: &str,
        equipment: &EquipmentModel<'_>,
    ) -> Label {
        if variant.display_name.is_empty() {
            for key in [equipment.derived_variant_name, equipment.variant_name] {
                if !key.is_empty() {
                    return self.prefixed(variant.creator_link, key);
                }
            }
        }
        self.display(variant, equipment_name)
    }
}

pub fn number_repeats(labels: &mut [Label]) {
    let mut seen: BTreeMap<Vec<u8>, u32> = BTreeMap::new();
    let mut unknown: Option<String> = None;
    for label in labels.iter_mut() {
        match (label.as_mut(), &unknown) {
            (Err(reason), None) => unknown = Some(reason.clone()),
            (Err(_), Some(_)) => {}
            (Ok(_), Some(reason)) => {
                *label = Err(format!(
                    "its repeat number depends on an earlier unknown label ({reason})"
                ));
            }
            (Ok(text), None) => {
                let count = seen.entry(text.clone()).or_default();
                *count += 1;
                if *count > 1 {
                    text.push(b' ');
                    text.extend_from_slice(count.to_string().as_bytes());
                }
            }
        }
    }
}

pub fn second_row(default: &[u8], rows: &[&Label]) -> Result<Option<usize>, String> {
    if rows.is_empty() {
        return Ok(None);
    }
    let wraps = rows.len() >= 256;
    let mut distinct: BTreeSet<&[u8]> = BTreeSet::from([default]);
    for (index, label) in rows.iter().enumerate() {
        let label = match label {
            Ok(label) => label.as_slice(),
            Err(reason) => return Err(reason.clone()),
        };
        if label == default {
            return Ok(Some(index));
        }
        if distinct.insert(label) && wraps && (distinct.len() - 1).is_multiple_of(256) {
            return Ok(Some(index));
        }
    }
    Ok(Some(0))
}
