use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::rows::reason;
use dataset::{ART, NAME, State};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_data::model::{Cell, Valid};
use widget_data::value::Reason;
use widget_data::{Format, TextValue, Value};
use widget_models::upgrades::{Branch, Figure, Held, Lead, Tree, Upgrade, UpgradesModel, Work};

use crate::agencies::{AGENCIES, UPGRADE_BRANCH, UPGRADE_COST, UPGRADE_DAYS_LEFT, UPGRADE_KEY, UPGRADE_LEVEL, UPGRADE_PROGRESS};
use crate::agency_upgrade_definitions::{self as defs, AGENCY_UPGRADE_DEFINITIONS};
use crate::agency_upgrades::{self as levels, AGENCY_UPGRADES};

pub const CHOOSE: &str = "Choose a country to see its intelligence agency";
pub const NOT_CREATED: &str = "Not Created";
pub const OPERATIVES: &str = "Operatives";
pub const DAYS: &str = "Days";
const NO_AGENCY: &str = "The recording holds no intelligence agency reading for this country at this hour";
const NO_START: &str = "The hour this upgrade was started is not recorded at this hour";
const NO_NAME: &str = "The recording holds no name for this entry";
const UNREAD: &str = "This was not read with the agency";
const READS: &[Read] = &[Read { dataset: &AGENCIES, params: &[] }, Read { dataset: &AGENCY_UPGRADES, params: &[] }, Read { dataset: &AGENCY_UPGRADE_DEFINITIONS, params: &[] }];
const OPTIONS: &[OptionSpec] = &[COUNTRY];

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(NO_NAME)),
    }
}

fn known(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(t)) => Some(t.as_str()),
        _ => None,
    }
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Value(v) => v.clone(),
        _ => Value::NotRecorded(reason(NO_NAME)),
    }
}

fn read<'a>(beside: &Beside<'a>, dataset: &dataset::Descriptor) -> Result<&'a State, Reason> {
    match beside.of(dataset) {
        Some(Side::Read(state)) => match &state.missing {
            Some(why) => Err(reason(why)),
            None => Ok(state),
        },
        Some(Side::Without(why)) => Err(reason(why)),
        None => Err(reason(UNREAD)),
    }
}

struct Column<'a>(&'a State);

impl Column<'_> {
    fn at(&self, key: &str) -> Result<usize, String> {
        self.0.table.column(key).ok_or_else(|| "This was not read with the agency".to_owned())
    }
}

#[derive(Default)]
struct Seen {
    reached: BTreeMap<u32, Value>,
    working: Option<(u32, Value)>,
}

#[derive(Default)]
struct Levels {
    by_upgrade: BTreeMap<(String, String), Seen>,
    unidentified: Option<Reason>,
}

fn levels_of(state: &State, slot: &str) -> Result<Levels, String> {
    let c = Column(state);
    let (branch, upgrade, level, reached, started) = (c.at(levels::BRANCH)?, c.at(levels::UPGRADE)?, c.at(levels::LEVEL)?, c.at(levels::REACHED)?, c.at(levels::STARTED)?);
    let t = &state.table;
    let prefix = format!("{slot}/");
    let mut seen = Levels::default();
    for (i, row) in t.rows().iter().enumerate() {
        if !row.key.as_str().starts_with(&prefix) {
            continue;
        }
        let (Some(b), Some(u)) = (known(t.cell(i, branch)), known(t.cell(i, upgrade))) else {
            seen.unidentified.get_or_insert_with(|| match (t.cell(i, branch), t.cell(i, upgrade)) {
                (Cell::Text(TextValue::NotRecorded(why)), _) | (_, Cell::Text(TextValue::NotRecorded(why))) => why.clone(),
                _ => reason(NO_NAME),
            });
            continue;
        };
        let Some(n) = value(t.cell(i, level)).exact().and_then(|n| u32::try_from(n.trunc()).ok()) else { continue };
        let entry = seen.by_upgrade.entry((b.to_owned(), u.to_owned())).or_default();
        match value(t.cell(i, reached)) {
            Value::NotApplicable(_) => entry.working = Some((n, value(t.cell(i, started)))),
            at => {
                entry.reached.insert(n, at);
            }
        }
    }
    Ok(seen)
}

struct Defined {
    branches: Vec<Branch>,
}

impl Defined {
    fn read(state: &State) -> Result<Defined, String> {
        let c = Column(state);
        let (branch, branch_name, upgrade, name, art, count) = (c.at(defs::BRANCH)?, c.at(defs::BRANCH_NAME)?, c.at(defs::UPGRADE)?, c.at(defs::NAME)?, c.at(defs::ART)?, c.at(defs::LEVELS)?);
        let t = &state.table;
        let mut branches: Vec<Branch> = Vec::new();
        for i in 0..t.len() {
            let (Some(b), Some(u)) = (known(t.cell(i, branch)), known(t.cell(i, upgrade))) else { continue };
            let levels = value(t.cell(i, count)).exact().and_then(|n| u32::try_from(n.trunc()).ok()).unwrap_or(1);
            let upgrade = Upgrade { key: Arc::from(u), name: text(t.cell(i, name)), art: t.cell(i, art).art().cloned(), levels, held: Held::Levels(Vec::new()), work: None };
            match branches.iter_mut().find(|x| &*x.key == b) {
                Some(found) => found.upgrades.push(upgrade),
                None => branches.push(Branch { key: Arc::from(b), name: text(t.cell(i, branch_name)), upgrades: vec![upgrade] }),
            }
        }
        Ok(Defined { branches })
    }

    fn upgrade(&mut self, branch: &str, key: &str) -> &mut Upgrade {
        let b = match self.branches.iter().position(|x| &*x.key == branch) {
            Some(b) => b,
            None => {
                self.branches.push(Branch { key: Arc::from(branch), name: raw(branch), upgrades: Vec::new() });
                self.branches.len() - 1
            }
        };
        let upgrades = &mut self.branches[b].upgrades;
        let u = match upgrades.iter().position(|x| &*x.key == key) {
            Some(u) => u,
            None => {
                upgrades.push(Upgrade { key: Arc::from(key), name: raw(key), art: None, levels: 1, held: Held::Levels(Vec::new()), work: None });
                upgrades.len() - 1
            }
        };
        &mut upgrades[u]
    }
}

fn raw(key: &str) -> TextValue {
    widget_data::Text::new(key).map_or_else(|_| TextValue::NotRecorded(reason(NO_NAME)), TextValue::Known)
}

fn held_levels(seen: &Seen) -> Vec<Value> {
    let top = seen.reached.keys().next_back().copied().unwrap_or(0);
    (1..=top).map(|n| seen.reached.get(&n).cloned().unwrap_or_else(|| Value::NotRecorded(reason(levels::SEEN_LATE)))).collect()
}

fn project(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<UpgradesModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let c = Column(state);
    let at = |key: &str| c.at(key);
    let rows: Vec<usize> = (0..t.len()).filter(|&i| t.rows()[i].key.as_str().split_once('#').map_or(t.rows()[i].key.as_str(), |(tag, _)| tag) == tag).collect();
    let status = at("status").map_err(views::not_recorded)?;
    let i = rows.iter().copied().find(|&i| matches!(t.cell(i, status), Cell::Empty)).or_else(|| rows.first().copied()).ok_or_else(|| NO_AGENCY.to_owned()).map_err(views::not_recorded)?;
    let slot = t.rows()[i].key.as_str().rsplit_once('#').map_or("", |(_, slot)| slot).to_owned();
    let created = matches!(t.cell(i, status), Cell::Empty);
    let defense = at("defense").map_err(views::not_recorded)?;
    let level = t.cell(i, defense);
    let work_key = t.cell(i, at(UPGRADE_KEY).map_err(views::not_recorded)?);
    let lead = Lead {
        flag: t.cell(i, at(ART.key).map_err(views::not_recorded)?).art().cloned(),
        name: text(t.cell(i, at("agency").map_err(views::not_recorded)?)),
        sub: text(t.cell(i, at(NAME.key).map_err(views::not_recorded)?)),
        status: (!created).then(|| raw(NOT_CREATED)),
        figures: vec![
            Figure { label: t.columns()[defense].label.clone(), value: crate::agencies::displayed_level(level).unwrap_or_else(|| level.clone()), of: None, format: Format::Amount, compact: false },
            Figure { label: Arc::from(OPERATIVES), value: t.cell(i, at("active").map_err(views::not_recorded)?).clone(), of: Some(t.cell(i, at("maximum").map_err(views::not_recorded)?).clone()), format: Format::Integer, compact: true },
        ],
        work: match work_key {
            Cell::Text(TextValue::NotRecorded(why)) => Some(why.clone()),
            _ => None,
        },
    };
    let branches = read(beside, &AGENCY_UPGRADE_DEFINITIONS).map_err(|why| why.to_string()).and_then(|defined| Defined::read(defined));
    let branches = match branches {
        Err(why) => Err(reason(&why)),
        Ok(mut defined) => {
            let mut starts = BTreeMap::new();
            let levels = match read(beside, &AGENCY_UPGRADES) {
                Ok(state) => levels_of(state, &slot).map_err(views::not_recorded)?,
                Err(why) => Levels { unidentified: Some(why), ..Levels::default() },
            };
            for ((b, u), seen) in levels.by_upgrade {
                let upgrade = defined.upgrade(&b, &u);
                let held = held_levels(&seen);
                upgrade.levels = upgrade.levels.max(u32::try_from(held.len()).unwrap_or(u32::MAX));
                upgrade.held = Held::Levels(held);
                if let Some(working) = seen.working {
                    starts.insert((b, u), working);
                }
            }
            if let (Some(b), Some(u)) = (known(t.cell(i, at(UPGRADE_BRANCH).map_err(views::not_recorded)?)), known(work_key)) {
                let level = value(t.cell(i, at(UPGRADE_LEVEL).map_err(views::not_recorded)?));
                let target = level.exact().and_then(|n| u32::try_from(n.trunc()).ok());
                let started = starts.remove(&(b.to_owned(), u.to_owned())).filter(|(n, _)| Some(*n) == target).map_or_else(|| Value::NotRecorded(reason(NO_START)), |(_, started)| started);
                let upgrade = defined.upgrade(b, u);
                upgrade.levels = upgrade.levels.max(target.unwrap_or(0));
                upgrade.work = Some(Work { level, done: value(t.cell(i, at(UPGRADE_PROGRESS).map_err(views::not_recorded)?)), cost: value(t.cell(i, at(UPGRADE_COST).map_err(views::not_recorded)?)), left: value(t.cell(i, at(UPGRADE_DAYS_LEFT).map_err(views::not_recorded)?)), started, unit: Arc::from(DAYS) });
            }
            if let Some(why) = levels.unidentified {
                for upgrade in defined.branches.iter_mut().flat_map(|b| &mut b.upgrades) {
                    if upgrade.held.count() == Some(0) {
                        upgrade.held = Held::NotRecorded(why.clone());
                    }
                }
            }
            Ok(defined.branches)
        }
    };
    let model = UpgradesModel { hour, tree: widget_data::model::Spec(Tree { lead, branches }) };
    Valid::new(model).map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "agency-upgrades",
    view: "default",
    title: "Agency Upgrades",
    group: "Intelligence",
    label: "Upgrades",
    family: Family::Upgrades,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Upgrades(project)),
};
