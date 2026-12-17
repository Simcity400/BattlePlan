use std::{collections::BTreeMap, sync::OnceLock};
use replay_derive::naval_math::dominance_value;

use content_reader_defines::defines::Defines;
use content_reader_map::map::{MapData, ProvinceKind};
use content_reader_key_names::terrain::TerrainDefinitions;
use content_reader_regions::regions::StrategicRegion;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;

use map_display_data::landscape::Attributes;
use replay_derive::directed_wars::Owner;
use viewer_foundation::visibility::Families;

pub type Fact<T> = Result<T, String>;


#[derive(Clone)]
struct RegionContent {
    name: String,
    minimum: Fact<i64>,
    gradient: Option<u8>,
    has_sea: bool,
}

#[derive(Clone)]
pub struct Content {
    regions: BTreeMap<u32, RegionContent>,
    ratio: Fact<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fill {
    pub attributes: BTreeMap<u32, Attributes>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Supremacy {
    pub country: u32,
    pub current: i64,
    pub previous: i64,
}

pub trait Relations {
    fn links(&self) -> Result<&BTreeMap<u32, u32>, String>;
    fn family(&self, links: &BTreeMap<u32, u32>, source: u32, viewer: u32) -> Fact<bool>;
    fn war(&self, source: u32, viewer: u32) -> Fact<bool>;
    fn blockades(&self) -> Fact<&[(u32, u32)]>;
}

#[derive(Clone, Debug, Default)]
pub struct Sides(Vec<(u32, Fact<Side>)>);

impl Sides {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn reread(&mut self, relations: &dyn Relations, viewer: u32) -> Vec<u32> {
        let mut moved = Vec::new();
        for (raw, held) in &mut self.0 {
            let now = side(relations, *raw, viewer);
            if *held != now {
                *held = now;
                moved.push(*raw);
            }
        }
        moved
    }
}

impl Content {
    pub fn new(
        map: &MapData,
        regions: &BTreeMap<u32, StrategicRegion>,
        terrain: Result<&TerrainDefinitions, &str>,
        defines: &Defines,
    ) -> Self {
        Self {
            regions: regions.iter().map(|(&id, region)| {
                let minimum = terrain.map_err(str::to_owned).and_then(|terrain| {
                    let category = region.naval_terrain.as_ref().and_then(|name| terrain.category(name.as_bytes()))
                        .or_else(|| terrain.category(b"ocean"));
                    category.map(|index| terrain.categories[index].minimum_seazone_dominance)
                        .ok_or_else(|| format!("naval terrain {} and executable ocean fallback absent from recorded content", region.naval_terrain.as_deref().unwrap_or("ocean")))
                });
                let kinds = region.provinces.iter().filter_map(|id| map.definitions.get(id)).map(|p| (p.id, p.kind)).collect::<BTreeMap<_,_>>();
                let sea = kinds.values().filter(|&&kind| kind == ProvinceKind::Sea).count() as u64;
                let fraction = if kinds.is_empty() { 0 } else { sea * 100_000 / kinds.len() as u64 };
                (id, RegionContent { name:region.name_key.clone(), minimum, gradient:(fraction < 1_000).then_some(255), has_sea:sea != 0 })
            }).collect(),
            ratio: defines.fixed5("NNavy", "DOMINANCE_CONTROLLED_THRESHOLD_RATIO").map_err(|e| e.to_string()),
        }
    }

    pub fn read(&self, frame: &DecodedFrame, viewer: u32) -> Fill {
        let rows = frame
            .complete::<tables::NavalSupremacy>()
            .map_err(|e| e.to_string());
        let grouped = rows.as_ref().map(|rows| {
            let mut groups: BTreeMap<u32, Vec<Supremacy>> = BTreeMap::new();
            for row in *rows {
                groups.entry(row.region).or_default().push(Supremacy {
                    country: row.country,
                    current: row.current,
                    previous: row.previous,
                });
            }
            groups
        });
        let relations = FrameRelations {
            frame,
            links: frame
                .complete::<tables::CountryLinks>()
                .map(|rows| {
                    rows.iter()
                        .map(|r| (r.id, r.canonical_slot))
                        .collect::<BTreeMap<_, _>>()
                })
                .map_err(|e| e.to_string()),
            factions: OnceLock::new(),
            subjects: OnceLock::new(),
            blockades: OnceLock::new(),
        };
        let epoch = cache_epoch(
            frame.hour,
            frame.tables[replay_data::rows::TableId::NavalSupremacy.index()].sampled_at(),
        );
        let mut sides = Sides::default();
        let mut fill = Fill::default();
        let mut refused = Vec::new();
        for &id in self.regions.keys() {
            let values = grouped
                .as_ref()
                .map(|groups| groups.get(&id).map(Vec::as_slice).unwrap_or_default())
                .map_err(|reason| (*reason).clone());
            let (attributes, reason) =
                self.region(id, &epoch, values, &relations, viewer, &mut sides);
            refused.extend(reason);
            fill.attributes.insert(id, attributes);
        }
        fill.warnings.extend(withheld(&refused));
        fill
    }


    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.regions.keys().copied()
    }

    pub fn sea(&self, id: u32) -> bool {
        self.regions.get(&id).is_some_and(|region| region.has_sea)
    }

    pub fn region(
        &self,
        id: u32,
        epoch: &Fact<()>,
        values: Result<&[Supremacy], String>,
        relations: &dyn Relations,
        viewer: u32,
        sides: &mut Sides,
    ) -> (Attributes, Option<String>) {
        let Some(RegionContent {
            name,
            minimum,
            gradient,
            has_sea,
        }) = self.regions.get(&id)
        else {
            return (Attributes::default(), None);
        };
        let result = (|| {
            if !has_sea {
                return Ok([0, 0]);
            }
            epoch.clone()?;
            let values = values?;
            classify(
                values,
                *minimum.as_ref().map_err(Clone::clone)?,
                *self.ratio.as_ref().map_err(Clone::clone)?,
                &mut |raw| match sides.0.binary_search_by_key(&raw, |held| held.0) {
                    Ok(at) => sides.0[at].1.clone(),
                    Err(at) => {
                        let value = side(relations, raw, viewer);
                        sides.0.insert(at, (raw, value.clone()));
                        value
                    }
                },
                &|raw| blockade(relations, raw, viewer),
            )
        })();
        let ([control, contested], reason) = match result {
            Ok(value) => (value, None),
            Err(reason) => ([0, 0], Some(format!("region {id} ({name}): {reason}"))),
        };
        (
            Attributes {
                control,
                contested,
                gradient: *gradient,
            },
            reason,
        )
    }
}

pub fn withheld(refused: &[String]) -> Option<String> {
    (!refused.is_empty()).then(|| {
        format!(
            "Naval dominance FX withheld for {} strategic regions: {}",
            refused.len(),
            refused.join("; ")
        )
    })
}

struct FrameRelations<'a> {
    frame: &'a DecodedFrame,
    links: Fact<BTreeMap<u32, u32>>,
    factions: OnceLock<Fact<Families>>,
    subjects: OnceLock<Fact<Families>>,
    blockades: OnceLock<Fact<Vec<(u32, u32)>>>,
}

impl Relations for FrameRelations<'_> {
    fn links(&self) -> Result<&BTreeMap<u32, u32>, String> {
        self.links.as_ref().map_err(Clone::clone)
    }

    fn family(&self, links: &BTreeMap<u32, u32>, source: u32, viewer: u32) -> Fact<bool> {
        family(self.frame, links, source, viewer, &self.factions, &self.subjects)
    }

    fn war(&self, source: u32, viewer: u32) -> Fact<bool> {
        Owner::new(self.frame, source)?.pointer_active_slot(viewer)
    }

    fn blockades(&self) -> Fact<&[(u32, u32)]> {
        self.blockades
            .get_or_init(|| {
                let blockade = replay_derive::fixed_layout::recorded_fixed(
                    self.frame,
                    replay_derive::fixed_layout::FixedToken::NavalBlockadeRelation,
                )?;
                let rows = self
                    .frame
                    .complete::<tables::RelationTuples>()
                    .map_err(|e| e.to_string())?;
                Ok(rows
                    .iter()
                    .filter(|row| row.type_id == blockade)
                    .map(|row| (row.first_country, row.second_country))
                    .collect())
            })
            .as_deref()
            .map_err(Clone::clone)
    }
}

fn side(relations: &dyn Relations, raw: u32, viewer: u32) -> Fact<Side> {
    let links = relations.links()?;
    let slot = canonical(links, raw)?;
    if relations.family(links, slot, viewer)? {
        return Ok(Side::Friendly);
    }
    if relations.war(raw, viewer)? {
        Ok(Side::Enemy)
    } else {
        Ok(Side::Neutral)
    }
}

fn blockade(relations: &dyn Relations, raw: u32, viewer: u32) -> Fact<bool> {
    let links = relations.links()?;
    let source = canonical(links, raw)?;
    if source == 0 || viewer == 0 {
        return Err("naval blockade pointer for canonical Country0 is not recorded".into());
    }
    for &(first, second) in relations.blockades()? {
        if canonical(links, first)? == source && canonical(links, second)? == viewer {
            return Ok(true);
        }
    }
    Ok(false)
}

fn family(
    frame: &DecodedFrame,
    links: &BTreeMap<u32, u32>,
    source: u32,
    viewer: u32,
    factions: &OnceLock<Fact<Families>>,
    subjects: &OnceLock<Fact<Families>>,
) -> Fact<bool> {
    if source == viewer && source != 0 {
        return Ok(true);
    }
    let zero_faction = if viewer == 0 {
        let [row] = frame
            .complete::<tables::ReservedCountryNaming>()
            .map_err(|e| e.to_string())?
        else {
            return Err("Country0 naval family naming singleton missing or duplicated".into());
        };
        Some(
            row.faction
                .require("ReservedCountryNaming.faction")?
                .ok_or("Country0 naval family faction capture refused")?,
        )
    } else {
        None
    };
    let roster_member = if zero_faction == Some(0) {
        source == 0
    } else {
        let faction = factions
            .get_or_init(|| {
                let mut family = Families::default();
                family.read_factions(frame, links).map_err(str::to_owned)?;
                Ok(family)
            })
            .as_ref()
            .map_err(Clone::clone)?;
        if let Some(handle) = zero_faction {
            faction.member_of_faction(source, handle)
        } else {
            faction.same_faction(source, viewer)
        }
    };
    if roster_member {
        return Ok(true);
    }
    if source == 0 || viewer == 0 {
        return zero_subject(frame, links, source, viewer);
    }
    let family = subjects
        .get_or_init(|| {
            let mut family = Families::default();
            family.read_subjects(frame, links).map_err(str::to_owned)?;
            Ok(family)
        })
        .as_ref()
        .map_err(Clone::clone)?;
    Ok(family.family(source, viewer))
}

fn zero_subject(
    frame: &DecodedFrame,
    links: &BTreeMap<u32, u32>,
    source: u32,
    viewer: u32,
) -> Fact<bool> {
    if source == 0 {
        let rows = frame
            .complete::<tables::ReservedCountryNaming>()
            .map_err(|e| e.to_string())?;
        let [row] = rows else {
            return Err("Country0 naval family naming singleton missing or duplicated".into());
        };
        let packet = row
            .reverse_visibility
            .require("ReservedCountryNaming.reverse_visibility")?
            .as_ref()
            .ok_or("Country0 naval family reverse visibility refused")?;
        if !packet.sample_hour.fresh_at(frame.hour) {
            return Err("Country0 naval family reverse visibility stale".into());
        }
        let cell = packet
            .cells
            .get(viewer as usize)
            .and_then(Option::as_ref)
            .ok_or("Country0 naval family target cell missing")?;
        let subject = cell.subject.as_ref().ok_or(
            "Country0 naval family cached subject pointer not recorded at the reached branch",
        )?;
        return replay_derive::transport_subject_access::matches(
            subject,
            cell.target
                .ok_or_else(|| "Country0 naval family target refused".into()),
            |raw| canonical(links, raw),
        );
    }
    let country = frame
        .complete::<tables::Countries>()
        .map_err(|e| e.to_string())?
        .iter()
        .find(|r| r.canonical_slot == source)
        .ok_or("naval family source country missing")?;
    let row = frame
        .complete::<tables::CountryCounterInputs>()
        .map_err(|e| e.to_string())?;
    let row = row
        .iter()
        .find(|row| row.country == country.id)
        .ok_or("Country0 naval family forward source missing")?;
    let packet = row
        .forward_visibility
        .require("CountryCounterInputs.forward_visibility")?
        .as_ref()
        .ok_or("Country0 naval family forward visibility refused")?;
    let subject = packet
        .subject
        .as_ref()
        .ok_or("naval family cached subject pointer not recorded at the reached branch")?;
    replay_derive::transport_subject_access::matches(
        subject,
        packet
            .target
            .ok_or_else(|| "naval family target refused".into()),
        |raw| canonical(links, raw),
    )
}

pub fn cache_epoch(hour: replay_data::Hour, sampled: Option<replay_data::Hour>) -> Fact<()> {
    match sampled {
        Some(sample) if sample <= hour && sample.div_euclid(24) == hour.div_euclid(24) => Ok(()),
        Some(sample) => Err(format!(
            "NavalSupremacy sampled at hour {sample} cannot certify native midnight cache epoch at {hour}"
        )),
        None => Err("NavalSupremacy acquisition provenance is unrecorded".into()),
    }
}

pub fn canonical(links: &BTreeMap<u32, u32>, raw: u32) -> Fact<u32> {
    if raw == 0 {
        Ok(0)
    } else {
        links
            .get(&raw)
            .copied()
            .ok_or_else(|| format!("naval dominance raw country link {raw} is missing"))
    }
}

pub fn subject(
    subject: &replay_data::rows::ZeroSubjectInputs,
    target: Fact<u32>,
    links: &BTreeMap<u32, u32>,
) -> Fact<bool> {
    replay_derive::transport_subject_access::matches(subject, target, |raw| canonical(links, raw))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Friendly,
    Enemy,
    Neutral,
}

fn quotient(numerator: i64, denominator: i64) -> Fact<i64> {
    if denominator == 0 {
        return Ok(100_000);
    }
    if (numerator as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
        return Ok(u32::MAX as i64);
    }
    numerator
        .wrapping_mul(100_000)
        .checked_div(denominator)
        .ok_or_else(|| "native naval dominance signed division would overflow".into())
}

fn classify(
    rows: &[Supremacy],
    minimum: i64,
    ratio: i64,
    side: &mut dyn FnMut(u32) -> Fact<Side>,
    blockade: &dyn Fn(u32) -> Fact<bool>,
) -> Fact<[u8; 2]> {
    let (mut friendly, mut enemy) = (0_i64, 0_i64);
    let mut highest = [None; 2];
    for row in rows {
        if highest[0].is_none_or(|value| row.current > value) {
            highest[1] = highest[0];
            highest[0] = Some(row.current);
        } else if highest[1].is_none_or(|value| row.current > value) {
            highest[1] = Some(row.current);
        }
        if row.current == 0 {
            continue;
        }
        match side(row.country)? {
            Side::Friendly => friendly = friendly.wrapping_add(row.current),
            Side::Enemy => enemy = enemy.wrapping_add(row.current),
            Side::Neutral => {}
        }
    }
    let threshold = dominance_value(minimum, ratio);
    let control = if (quotient(friendly, enemy)? < ratio && quotient(enemy, friendly)? < ratio)
        || (friendly < threshold && enemy < threshold)
    {
        0
    } else if friendly >= enemy {
        255
    } else {
        128
    };
    let rank = usize::from(control != 0);
    let Some(selected) = highest[rank] else {
        return Ok([control, 0]);
    };
    let mut contested = None;
    for row in rows.iter().filter(|r| r.current == selected) {
        let value = if row.current <= row.previous {
            0
        } else {
            match side(row.country)? {
                Side::Friendly => 255,
                Side::Enemy => 128,
                Side::Neutral => {
                    if blockade(row.country)? {
                        128
                    } else {
                        0
                    }
                }
            }
        };
        if contested.is_some_and(|old| old != value) {
            return Err(format!(
                "native sorted dominance rank {rank} has ambiguous equal-current countries"
            ));
        }
        contested = Some(value);
    }
    Ok([control, contested.unwrap_or(0)])
}
