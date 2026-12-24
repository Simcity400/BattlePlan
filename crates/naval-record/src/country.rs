use crate::hour::{Held, recorded, text};
use crate::{Notes, Source};
use content_reader_military::doctrines::{self, Database};
use content_reader_parser::tokens::Token;
use engine_executable::native_values::technology::CLASSIFIER_RESEARCHING;
use game_naval::factors::Factors;
use naval_loadout::spirits as country_spirits;
use naval_setup::setup::{Design, Doctrine, Maker, Track};
use recorded_content::RecordedStack;
use recording::{Cell, ColumnId, Field, Generation, Point, Scalar, TableId};
use replay_data::rows::{HiredAdvisorRow, List, Recorded, ResearchTechnologyRow, TableId as Table, VariantDesignState, VariantStatsRow, tables};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const VARIABLES: &[Table] = &[Table::ScriptVariables, Table::ScriptVariableNames, Table::ScriptVariableValues];
const COUNTRY_SCOPE: u8 = 1;
const COUNTRY_VALUE: [u8; 5] = [0x40, 0, 0, 0, 0];

pub fn technologies(held: &Held<'_>, slot: u32, notes: &mut Notes) -> BTreeSet<String> {
    let names: BTreeMap<u32, &[u8]> =
        held.noted::<tables::TechnologyDefinitions>("technology names", notes).iter().map(|row| (row.technology_handle, row.id.as_slice())).collect();
    held.noted::<tables::ResearchTechnologies>("research", notes)
        .iter()
        .filter(|row| held.slot(row.country) == Some(slot) && (row.researched != 0 || finished(held, row)))
        .filter_map(|row| text(names.get(&row.technology_handle)?))
        .collect()
}

fn finished(held: &Held<'_>, row: &ResearchTechnologyRow) -> bool {
    let done = |point: &Point| matches!(point, Point::Value { cell: Cell::Value(flag), .. } if flag.number() == Some(1));
    row.classifier == CLASSIFIER_RESEARCHING
        && past(held, Table::ResearchTechnologies, "researched", row.key()).is_some_and(|points| points.iter().any(done))
}

pub fn ideas(held: &Held<'_>, slot: u32, notes: &mut Notes) -> BTreeSet<String> {
    let active = held.noted::<tables::ActiveIdeas>("national spirits and laws", notes).iter().map(|row| (row.country, &row.token));
    let timed = held.rows::<tables::TimedIdeas>().iter().map(|row| (row.country, &row.token));
    let hired = held.rows::<tables::HiredAdvisors>().iter();
    let hired = hired.filter(|row| trained(held, row).is_none_or(|values| values.is_empty() && !generated(held, row))).map(|row| (row.country, &row.idea));
    active.chain(timed).chain(hired).filter(|(country, _)| held.slot(*country) == Some(slot)).filter_map(|(_, token)| text(token)).collect()
}

fn generated(held: &Held<'_>, hired: &HiredAdvisorRow) -> bool {
    let character = held.row::<tables::Characters>(u128::from(hired.character));
    character.is_some_and(|row| row.template_present == 0 || row.template_generated != 0)
}

fn trained(held: &Held<'_>, hired: &HiredAdvisorRow) -> Option<BTreeMap<String, i64>> {
    let roles = held.rows::<tables::AdvisorRoles>().iter();
    let role = roles.filter(|role| role.character == hired.character).find(|role| role.idea.eq_ignore_ascii_case(&hired.idea))?;
    let mut sum = Factors::default();
    for entry in recorded(&role.modifier_cache)?.entries {
        let name = held.row::<tables::ModifierDefinitions>(u128::from(entry.definition)).and_then(|row| held.token(row.token))?;
        if let Some(factor) = Factors::named(&name) {
            sum[factor] += entry.value;
        }
    }
    Some(sum.iter().map(|(factor, value)| (factor.name().to_owned(), value)).collect())
}

pub fn bonuses(held: &Held<'_>, slot: u32, notes: &mut Notes) -> BTreeMap<String, BTreeMap<String, i64>> {
    let mut out = BTreeMap::new();
    for hired in held.rows::<tables::HiredAdvisors>().iter().filter(|row| held.slot(row.country) == Some(slot)) {
        if let (Some(token), Some(values)) = (text(&hired.idea), trained(held, hired)) {
            out.insert(token, values);
        }
    }
    spirits(held, slot, notes, &mut out);
    out.retain(|_, values| !values.is_empty());
    out
}

fn spirits(held: &Held<'_>, slot: u32, notes: &mut Notes, out: &mut BTreeMap<String, BTreeMap<String, i64>>) {
    let rows: Vec<_> = held.rows::<tables::DynamicModifiers>().iter().filter(|row| row.enabled != 0 && held.slot(row.country) == Some(slot)).collect();
    if rows.is_empty() {
        return;
    }
    let read = RecordedStack::of(&held.source.facts.definitions)
        .and_then(|stack| engine_executable::executable_tables::scope(stack.tables, || country_spirits::dynamics(&stack.content.layers)).ok());
    let Some(known) = read else {
        notes.add("The recording's country modifiers could not be read, so their naval bonuses are left out.");
        return;
    };
    for row in rows {
        let Some(token) = text(&row.token) else { continue };
        let values = match known.find(&token) {
            Ok(Some(found)) if !country_spirits::naval(found) => continue,
            Ok(Some(found)) => country_spirits::recorded(found, &row.values),
            _ => None,
        };
        match values {
            Some(values) => {
                out.insert(token, values);
            }
            None => notes.add(format!("The naval bonuses of {token} are left out because its definition does not match the recording.")),
        }
    }
}

pub fn targets(held: &Held<'_>, spirits: &BTreeSet<String>, notes: &mut Notes) -> BTreeMap<String, String> {
    let known = RecordedStack::of(&held.source.facts.definitions)
        .and_then(|stack| engine_executable::executable_tables::scope(stack.tables, || country_spirits::aimed_by_variable(&stack.content.layers)).ok());
    let Some(known) = known else {
        notes.add("The recording's spirits could not be read, so bonuses against one country may be left out.");
        return BTreeMap::new();
    };
    let wanted: BTreeSet<&String> = spirits.iter().filter_map(|spirit| known.get(&spirit.to_ascii_lowercase())).flatten().collect();
    if wanted.is_empty() {
        return BTreeMap::new();
    }
    let variables = Held::read(held.source, held.hour, &[VARIABLES]).ok();
    let read = |wanted: &str| aimed_at(held, variables.as_ref()?, wanted);
    let found = wanted.into_iter().map(|wanted| (wanted.clone(), read(wanted).unwrap_or_default()));
    found.collect()
}

fn aimed_at(held: &Held<'_>, variables: &Held<'_>, wanted: &str) -> Option<String> {
    let (tag, name) = wanted.split_once('.')?;
    let owned = |kind: u8, country: u32| kind == COUNTRY_SCOPE && held.slot(country).and_then(|slot| held.tag(slot)).is_some_and(|held| held.eq_ignore_ascii_case(tag));
    let named = |held: &[u8]| held.eq_ignore_ascii_case(name.as_bytes());
    let kept = variables.rows::<tables::ScriptVariables>().iter().filter(|row| owned(row.scope_kind, row.scope_id));
    let kept = kept.flat_map(|row| &row.entries).rev().find(|entry| named(&entry.name)).map(|entry| entry.value_raw);
    let value = kept.or_else(|| {
        let id = variables.rows::<tables::ScriptVariableNames>().iter().find(|row| named(&row.name))?.id;
        let values = variables.rows::<tables::ScriptVariableValues>().iter();
        values.filter(|row| row.var_id == id).find(|row| owned(row.scope_kind, row.scope_id)).map(|row| row.value_raw)
    })?;
    let [first, second, third, rest @ ..] = value.to_le_bytes();
    (rest == COUNTRY_VALUE).then(|| String::from_utf8_lossy(&[first, second, third]).into_owned())
}

fn library(source: &Source<'_>) -> Option<Arc<Result<Database, String>>> {
    let stack = RecordedStack::of(&source.facts.definitions)?;
    let layers = &stack.content.layers;
    engine_executable::executable_tables::scope(stack.tables, || {
        layers.product("naval record doctrines", 1, &[], |_| Ok(doctrines::read(layers).map_err(|error| error.to_string()))).ok()
    })
}

pub fn doctrines(held: &Held<'_>, slot: u32, notes: &mut Notes) -> (Doctrine, Vec<Doctrine>) {
    let folders = held.noted::<tables::DoctrineFolders>("doctrines", notes);
    let chosen: Vec<(u32, String)> = folders
        .iter()
        .filter(|row| row.slot == slot)
        .filter_map(|row| Some((row.ordinal, held.token(row.grand_doctrine?)?)))
        .collect();
    if chosen.is_empty() {
        return Default::default();
    }
    let library = library(&held.source);
    let Some(Ok(library)) = library.as_deref() else {
        notes.add("The recording's doctrine files could not be read, so no doctrine is set.");
        return Default::default();
    };
    let mut naval = None;
    let mut others = Vec::new();
    for (folder, grand) in chosen {
        let Some(sources) = library.tactic_sources.grand.get(&Token::c_str(grand.as_bytes())) else {
            notes.add(format!("The doctrine {grand} is left out because its files do not define it."));
            continue;
        };
        let doctrine = Doctrine { tracks: tracks(held, (slot, folder), &sources.tracks, notes), grand: Some(grand) };
        if naval.is_none() && sources.xp_type.eq_ignore_ascii_case(b"navy") {
            naval = Some(doctrine);
        } else {
            others.push(doctrine);
        }
    }
    (naval.unwrap_or_default(), others)
}

fn tracks(held: &Held<'_>, (slot, folder): (u32, u32), defined: &[Token], notes: &mut Notes) -> BTreeMap<String, Track> {
    let mut tracks = BTreeMap::new();
    for row in held.noted::<tables::DoctrineTracks>("doctrine tracks", notes).iter().filter(|row| row.slot == slot && row.folder == folder) {
        let Some(subdoctrine) = row.sub_doctrine.and_then(|token| held.token(token)) else { continue };
        let track = usize::try_from(row.ordinal).ok().and_then(|at| defined.get(at));
        let Some(Token::Name(track)) = track else {
            notes.add(format!("{subdoctrine} is on a doctrine track its files do not define, so it is left out."));
            continue;
        };
        let rewards = u8::try_from(row.rewards.max(0)).unwrap_or(u8::MAX);
        tracks.insert(String::from_utf8_lossy(track).into_owned(), Track { subdoctrine, rewards });
    }
    tracks
}

fn past(held: &Held<'_>, table: Table, field: &'static str, key: u128) -> Option<Vec<Point>> {
    let field = u16::try_from(dataset::fold::column(table, field)).ok()?;
    let column = ColumnId { table: TableId::from(table), field: Field::Value(field) };
    let first = held.source.line.stretches.first()?.first;
    let generation = Generation::new(0);
    let mut batch = held.source.reader.batch(&generation);
    let asked = batch.history(held.source.line, column, key, first..=held.hour);
    Some(batch.run(None).take(asked).ok()?.points)
}

fn earlier(held: &Held<'_>, organisation: u64, count: usize) -> Option<Vec<u32>> {
    let points = past(held, Table::IndustrialOrganisationDetails, "unlocked", u128::from(organisation))?;
    points.iter().rev().find_map(|point| match point {
        Point::Value { cell: Cell::Value(Scalar::Bytes(bytes)), .. } => {
            List::<u32>::Encoded(bytes).to_vec().ok().filter(|held| held.len() == count)
        }
        _ => None,
    })
}

fn maker(held: &Held<'_>, state: &VariantDesignState, name: &str, notes: &mut Notes) -> Option<Maker> {
    if !state.design_team_serialized || state.design_team == 0 {
        return None;
    }
    let key = u128::from(state.design_team);
    let organisation = held.row::<tables::IndustrialOrganisations>(key).and_then(|row| held.token(row.token));
    let Some(organisation) = organisation else {
        notes.add(format!("The recording does not name the designer of {name}, so it has none."));
        return None;
    };
    let count = usize::try_from(state.design_team_traits).unwrap_or(0);
    let now = held.row::<tables::IndustrialOrganisationDetails>(key).map(|row| row.unlocked.clone());
    let traits = now.filter(|held| held.len() == count).or_else(|| earlier(held, state.design_team, count));
    if traits.is_none() {
        notes.add(format!("The recording does not hold which designer traits {name} was drawn up with, so it has none."));
    }
    Some(Maker { organisation, traits: traits.unwrap_or_default().into_iter().filter_map(|token| held.token(token)).collect() })
}

fn drawn(held: &Held<'_>, variant: u64, design: &Recorded<Arc<VariantDesignState>>) -> Vec<(u32, i64)> {
    let cached = match design {
        Recorded::Value(state) => state.stat_cache.as_slice(),
        Recorded::NotRecorded => &[],
    };
    let apart = held.row::<tables::VariantStats>(u128::from(variant)).into_iter().flat_map(|row| VariantStatsRow::LANE_STATS.into_iter().zip(row.values));
    cached.iter().map(|entry| (entry.index, entry.value)).chain(apart.filter_map(|(index, value)| Some((index, value?)))).collect()
}

pub fn design(held: &Held<'_>, variant: u64, notes: &mut Notes) -> Option<Design> {
    let row = held.row::<tables::VariantDefinitions>(u128::from(variant));
    let Some((row, hull)) = row.and_then(|row| Some((row, held.token(row.equipment_token)?))) else {
        notes.add("Some ships are left out because the recording does not hold their design.");
        return None;
    };
    let name = held.design_name(row).unwrap_or_else(|| hull.clone());
    let (modules, upgrades) = (held.every::<tables::VariantModules>(), held.every::<tables::VariantUpgrades>());
    let maker = match &row.design {
        Recorded::Value(state) => maker(held, state, &name, notes),
        Recorded::NotRecorded => {
            notes.add("The recording does not hold who designed these ships, so they have no designer.");
            None
        }
    };
    Some(Design {
        modules: modules
            .filter(|held| held.variant == variant && held.definition_active != 0)
            .filter_map(|row| Some((held.token(row.slot)?, held.token(row.definition_token)?)))
            .collect(),
        upgrades: upgrades
            .filter(|held| held.variant == variant && held.level > 0)
            .filter_map(|row| Some((held.token(u32::try_from(row.definition_token).ok()?)?, row.level)))
            .collect(),
        maker,
        hull,
        name,
        built_as: None,
        apart: BTreeMap::new(),
        drawn: drawn(held, variant, &row.design),
    })
}
