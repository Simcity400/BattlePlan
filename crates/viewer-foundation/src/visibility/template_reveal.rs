use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defines {
    pub army_maximum: i64,
    pub basic: i64,
    pub standard: i64,
    pub count: [i64; 3],
}

impl Defines {
    pub fn load(content: &content_reader_defines::defines::Defines) -> io::Result<Self> {
        let maximum = content.fixed5_array("NIntel", "COUNTRY_LEVEL_INTEL_MAXIMUMS")?;
        if maximum.len() != 4 {
            return Err(invalid(
                "COUNTRY_LEVEL_INTEL_MAXIMUMS must hold four values",
            ));
        }
        Ok(Self {
            army_maximum: maximum[1],
            basic: content.fixed5("NIntel", "ARMY_MIN_INTEL_TO_SHOW_BASIC_TEMPLATE_INFO")?,
            standard: content.fixed5(
                "NIntel",
                "ARMY_MIN_INTEL_RATIO_NEEDED_FOR_DISPLAYING_FAKE_ENEMY_INTEL_IN_LEDGER",
            )?,
            count: [
                content.fixed5("NIntel", "ARMY_TEMPLATE_UNIT_COUNT_INTEL_MIN")?,
                content.fixed5("NIntel", "ARMY_TEMPLATE_UNIT_COUNT_INTEL_MAX")?,
                content.fixed5(
                    "NIntel",
                    "ARMY_TEMPLATE_UNIT_COUNT_INTEL_RANGE_AT_LOWEST_INTEL",
                )?,
            ],
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disclosure {
    pub fraction: i64,
    pub basic: bool,
    pub standard: bool,
    count: [i64; 3],
}

impl Disclosure {
    pub fn read(
        frame: &DecodedFrame,
        links: &BTreeMap<u32, u32>,
        raw_viewer: u32,
        raw_target: u32,
        fog: bool,
        defines: &Defines,
    ) -> Result<Self, &'static str> {
        let fraction = if !fog {
            100_000
        } else {
            let viewer = map_intel_slot(links, raw_viewer)?;
            let target = map_intel_slot(links, raw_target)?;
            let shared = if viewer == 0 {
                raw_target == 0 || reverse_zero_shared(frame, links, target)?
            } else if target == 0 {
                forward_zero_shared(frame, links, viewer)?
            } else {
                Relations::read(frame, links)?.shared(viewer, target)
            };
            if shared {
                100_000
            } else {
                let intel = Intel {
                    rows: complete::<tables::CountryIntel>(frame, "CountryIntel"),
                    raws: raw_references(links),
                };
                let army = if raw_target as i32 <= 0 {
                    0
                } else if viewer == 0 {
                    intel.zero_army(frame, raw_target, target)?
                } else {
                    intel.army(viewer, target)?
                };
                intel_fraction(army, defines.army_maximum)?
            }
        };
        Ok(Self {
            fraction,
            basic: defines.basic <= fraction,
            standard: defines.standard <= fraction,
            count: defines.count,
        })
    }

    pub fn template(&self, standard: u64, fake: u64) -> Option<u64> {
        self.basic.then_some(if self.standard || fake == 0 {
            standard
        } else {
            fake
        })
    }

    pub fn count(&self, template: u64, count: i32, seed: u32, hour: i32) -> ([i32; 2], bool) {
        (
            viewer_runtime::count_math::count_range_seeded(
                count,
                self.fraction,
                seed.wrapping_add((template >> 32) as u32)
                    .wrapping_add(0x4a2),
                hour,
                self.count,
            ),
            self.count[0] <= self.fraction,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub source_template: u64,
    pub template: u64,
    pub count: [i32; 2],
    pub count_known: bool,
}

pub use dashboard_text::template_facts::display_name;

fn resolve(
    frame: &DecodedFrame,
    links: &BTreeMap<u32, u32>,
    template: u64,
    target: u32,
    loc: &content_reader_localisation::localisation::Localisation,
) -> Result<u64, String> {
    let icons = complete::<tables::DivisionTemplateIcons>(frame, "DivisionTemplateIcons")?;
    let source = icons
        .iter()
        .find(|row| row.template == template)
        .ok_or_else(|| format!("template {template} source country missing"))?;
    let name = display_name(frame, template, loc)?;
    let effective = if source.foreign_country > 0 {
        source.foreign_country
    } else {
        source.country
    };
    let rosters = complete::<tables::DivisionTemplates>(frame, "DivisionTemplates")?;
    for raw in [source.country as u32, effective as u32, target] {
        let country = map_intel_slot(links, raw)?;
        let mut candidates = Vec::new();
        for row in rosters {
            if map_intel_slot(links, row.owner)? == country {
                let icon = icons
                    .iter()
                    .find(|icon| icon.template == row.template)
                    .ok_or_else(|| format!("template {} roster position missing", row.template))?;
                let ordinal = icon
                    .settings
                    .require("template settings")?
                    .as_ref()
                    .ok_or("template settings acquisition refused")?
                    .roster_ordinal;
                candidates.push((ordinal, row.template));
            }
        }
        candidates.sort_unstable_by_key(|&(ordinal, _)| ordinal);
        for (_, candidate) in candidates {
            if display_name(frame, candidate, loc)? == name {
                return Ok(candidate);
            }
        }
    }
    Err(format!(
        "template {template} display name has no source, effective or target roster match"
    ))
}

pub fn entries(
    frame: &DecodedFrame,
    links: &BTreeMap<u32, u32>,
    raw_viewer: u32,
    raw_target: u32,
    fog: bool,
    defines: &Defines,
    loc: &content_reader_localisation::localisation::Localisation,
) -> Result<Vec<Entry>, String> {
    let disclosure = Disclosure::read(frame, links, raw_viewer, raw_target, fog, defines)?;
    if !disclosure.basic {
        return Ok(Vec::new());
    }
    let target = map_intel_slot(links, raw_target)?;
    let divisions = complete::<tables::Divisions>(frame, "Divisions")?;
    let icons = (!disclosure.standard)
        .then(|| complete::<tables::ArmyIconInputs>(frame, "ArmyIconInputs"))
        .transpose()?;
    let mut counts = BTreeMap::<u64, i32>::new();
    for division in divisions {
        if map_intel_slot(links, division.roster_owner)? != target {
            continue;
        }
        let fake = if let Some(icons) = icons {
            icons
                .binary_search_by_key(&division.id, |row| row.division)
                .map(|at| icons[at].alternate_template)
                .map_err(|_| "ArmyIconInputs division missing")?
        } else {
            0
        };
        let template = disclosure.template(division.template, fake).unwrap();
        let count = counts.entry(template).or_default();
        *count = count.wrapping_add(1);
    }
    if counts.is_empty() {
        return Ok(Vec::new());
    }
    let [clock] = frame
        .complete_fields::<tables::Clock>(replay_data::rows::mask::<replay_data::rows::ClockRow>(&["seed"]))
        .map_err(|_| "Clock")?
    else {
        return Err("Clock singleton".into());
    };
    counts
        .into_iter()
        .map(|(source_template, count)| {
            let template = resolve(frame, links, source_template, raw_target, loc)?;
            let (count, count_known) =
                disclosure.count(template, count, clock.seed as u32, frame.hour);
            Ok(Entry {
                source_template,
                template,
                count,
                count_known,
            })
        })
        .collect()
}
