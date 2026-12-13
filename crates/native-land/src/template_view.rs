use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Format, TextValue, Value};
use widget_models::table::{MarkCell, TableBuilder, TableModel, TipLine, Who};

use crate::chosen;
use crate::template::known;
use crate::templates::TEMPLATES;

pub const COUNT_FOR: OptionSpec = OptionSpec {
    name: "countFor",
    label: "Expeditionary Forces Count For",
    kind: OptionKind::Choice { choices: &[("host", "Commanding Country"), ("owner", "Sending Country")], default: "host" },
};

pub const DETAIL: &str = "game:division-designer";
pub const SUBJECT: &str = "template:";

const CHOOSE: &str = "Choose a country to see its templates.";
const MISSING: &str = "Division templates were not recorded";
const OBSOLETE: &str = "A group of obsolete templates has no stats of its own";
const UNKNOWN: &str = "A group of templates whose status was not recorded has no stats of its own";
pub const NO_DESIGNER_STATS: &str = "The recording holds no division designer stats for templates";
const PRIORITY_SPRITE: &str = "GFX_division_priority_icon_strip";
const DEFAULT_PRIORITY: i128 = 1;

pub const DESIGNER_STATS: [(&str, &str); 26] = [
    ("production-cost", "Production Cost"),
    ("soft-attack", "Soft Attack"),
    ("hard-attack", "Hard Attack"),
    ("breakthrough", "Breakthrough"),
    ("organisation", "Organisation"),
    ("defense", "Defense"),
    ("armor", "Armor"),
    ("piercing", "Piercing"),
    ("hardness", "Hardness"),
    ("hp", "HP"),
    ("reconnaissance", "Reconnaissance"),
    ("speed", "Speed"),
    ("reliability", "Reliability"),
    ("fuel-usage", "Fuel Usage"),
    ("weight", "Weight"),
    ("recovery-rate", "Recovery Rate"),
    ("suppression", "Suppression"),
    ("supply-use", "Supply Use"),
    ("reliability-factor", "Reliability Factor"),
    ("trickleback", "Trickleback"),
    ("experience-loss", "Experience Loss"),
    ("air-attack", "Air Attack"),
    ("initiative", "Initiative"),
    ("entrenchment", "Entrenchment"),
    ("equipment-capture", "Equipment Capture"),
    ("fuel-capacity", "Fuel Capacity"),
];
const LEAD: usize = 5;
const NARROWING: [u16; LEAD] = [4, 1, 5, 6, 3];
const FIELDED_PRIORITY: u16 = 2;

enum Status {
    Current,
    Obsolete,
    Unknown(String),
}

const DETAILS: [(&str, &str); 8] = [
    ("line", "Line Battalions"),
    ("support", "Support Companies"),
    ("locked", "Locked"),
    ("recruits", "Recruits Regardless Of Manpower"),
    ("new-equipment", "Accepts New Equipment"),
    ("foreign-equipment", "Accepts Foreign Equipment"),
    ("manpower", "Manpower"),
    ("obsolete-since", "Obsolete Since"),
];
const YES: &str = "Yes";
const NO: &str = "No";

fn tips(t: &Table, row: usize, details: &[usize]) -> Vec<TipLine> {
    let mut tips = Vec::with_capacity(details.len());
    for (at, (&column, (_, label))) in details.iter().zip(DETAILS).enumerate() {
        let line = match at {
            0 | 1 => match chosen::text(t, row, column) {
                TextValue::NotApplicable(_) => continue,
                text => TipLine::text(label, text).strong(),
            },
            2..=5 => match chosen::value(t, row, column) {
                Value::Zero => TipLine::text(label, known(NO)),
                value if value.measured().is_some() => TipLine::text(label, known(YES)),
                value => TipLine::value(label, value, Format::Integer),
            },
            6 => TipLine::value(label, chosen::value(t, row, column), Format::Integer),
            _ => match chosen::number(t, row, column).and_then(|hour| i32::try_from(hour).ok()) {
                Some(hour) => TipLine::text(label, known(&format_day(hour))),
                None => match chosen::value(t, row, column) {
                    Value::NotApplicable(_) => continue,
                    value => TipLine::value(label, value, Format::Integer),
                },
            },
        };
        tips.push(if at == 0 || at == 2 { line.divider() } else { line });
    }
    tips
}

fn priority_badge(t: &Table, row: usize, priority: usize, rank: usize) -> Option<MarkCell> {
    let level = chosen::number(t, row, rank).filter(|&level| level != DEFAULT_PRIORITY)?;
    let frame = u32::try_from(level).ok()?;
    let name = chosen::text(t, row, priority);
    Some(MarkCell::Art(dataset::art::sprite_frame(PRIORITY_SPRITE, frame, name.text()?.as_str())))
}

fn stat(t: &Table, row: usize, column: Option<usize>) -> Value {
    column.map_or_else(|| Value::NotRecorded(reason(NO_DESIGNER_STATS)), |column| chosen::value(t, row, column))
}

fn printed(value: &Value, format: &Format) -> Result<String, String> {
    match value.measured() {
        Some(fixed) => widget_data::format::format_shown(fixed, format).map_err(|why| why.to_string()),
        None => Err(value.reason().map_or_else(|| NO_DESIGNER_STATS.to_owned(), |why| why.as_str().to_owned())),
    }
}

pub struct TemplateShown {
    pub template: u64,
    pub hour: i32,
    pub stats: Vec<(String, Result<String, String>)>,
}

const FIELD: char = '\u{1f}';
const MARK: [char; 2] = ['+', '-'];

impl TemplateShown {
    pub fn subject(&self) -> String {
        let mut out = format!("{SUBJECT}{}{FIELD}{}", self.template, self.hour);
        for (key, value) in &self.stats {
            let (mark, words) = match value {
                Ok(words) => (MARK[0], words),
                Err(why) => (MARK[1], why),
            };
            out.push(FIELD);
            out.push_str(key);
            out.push('=');
            out.push(mark);
            out.extend(words.chars().filter(|&c| c != FIELD));
        }
        out
    }

    pub fn of(subject: &str) -> Option<Self> {
        let mut fields = subject.strip_prefix(SUBJECT)?.split(FIELD);
        let template = fields.next()?.parse().ok()?;
        let hour = fields.next()?.parse().ok()?;
        let stats = fields
            .map(|field| {
                let (key, value) = field.split_once('=')?;
                let value = match value.chars().next()? {
                    '+' => Ok(value[1..].to_owned()),
                    '-' => Err(value[1..].to_owned()),
                    _ => return None,
                };
                Some((key.to_owned(), value))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { template, hour, stats })
    }
}

pub fn templates(options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = chosen::tag(options)?;
    let t = &state.table;
    let at = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (country, name, counter, fielded, width, priority, ordinal, obsolete, manpower) = (at("country").map_err(views::not_recorded)?, at("name").map_err(views::not_recorded)?, at("counter").map_err(views::not_recorded)?, at("fielded").map_err(views::not_recorded)?, at("width").map_err(views::not_recorded)?, at("priority").map_err(views::not_recorded)?, at("ordinal").map_err(views::not_recorded)?, at("obsolete").map_err(views::not_recorded)?, at("manpower").map_err(views::not_recorded)?);
    let (rank, training) = (at("priority-level").map_err(views::not_recorded)?, at("training-time").map_err(views::not_recorded)?);
    let details = DETAILS.map(|(key, _)| at(key)).into_iter().collect::<Result<Vec<_>, _>>().map_err(views::not_recorded)?;
    let designer: Vec<Option<usize>> = DESIGNER_STATS.iter().map(|(key, _)| t.column(key)).collect();
    let format_of = |column: Option<usize>| column.map_or(Format::Decimal1, |column| t.columns()[column].format.clone());
    let mut rows = chosen::rows(t, country, tag)?;
    rows.sort_by_key(|&row| (chosen::number(t, row, ordinal).is_none(), chosen::number(t, row, ordinal), t.rows()[row].key.as_str().parse::<u64>().ok()));
    let mut b = TableBuilder::new(hour);
    b.noun("Template", "Templates");
    let who = b.who("template", "Template").pinned().hint("Sorted by the game\u{2019}s roster order").id();
    let default_name = rows.iter().find(|&&row| chosen::number(t, row, rank) == Some(DEFAULT_PRIORITY)).and_then(|&row| chosen::text(t, row, priority).text().map(|name| name.as_str().to_owned()));
    let badge = match &default_name {
        Some(name) => b.mark("priority", "Priority").inapplicable(name).id(),
        None => b.mark("priority", "Priority").id(),
    };
    let stat_cols: Vec<_> = DESIGNER_STATS
        .iter()
        .zip(&designer)
        .enumerate()
        .map(|(index, ((key, label), &column))| {
            let col = b.figure(key, label, format_of(column)).absent(chosen::absent());
            match NARROWING.get(index) {
                Some(&narrowing) => col.priority(narrowing).id(),
                None => col.optional().id(),
            }
        })
        .collect();
    let fielded_col = b.figure("fielded", "Fielded", Format::Integer).priority(FIELDED_PRIORITY).absent(chosen::absent()).id();
    let width_col = b.figure("width", "Combat Width", Format::Width).optional().absent(chosen::absent()).id();
    let manpower_col = b.figure("manpower", "Manpower", Format::Integer).optional().absent(chosen::absent()).id();
    let training_col = b.figure("training-time", "Training Time", Format::Integer).unit("Days").optional().absent(chosen::absent()).id();
    b.product_order();
    if let Some(why) = chosen::withheld(population, "template") {
        b.warn(&why);
    }
    if rows.is_empty() {
        b.empty("No Division Templates", None);
    }
    let status = |row: usize| match t.cell(row, obsolete).value() {
        Some(Value::Known(_)) => Status::Obsolete,
        Some(Value::Zero) => Status::Current,
        other => Status::Unknown(other.and_then(Value::reason).map_or_else(|| "Template status was not recorded.".to_owned(), |r| r.as_str().to_owned())),
    };
    let (mut current, mut old, mut unknown, mut unknown_why) = (Vec::new(), Vec::new(), Vec::new(), None);
    for row in rows {
        match status(row) {
            Status::Current => current.push(row),
            Status::Obsolete => old.push(row),
            Status::Unknown(why) => {
                unknown_why.get_or_insert(why);
                unknown.push(row);
            }
        }
    }
    let template = |b: &mut TableBuilder, row: usize, parent: Option<&str>| {
        let key = t.rows()[row].key.as_str();
        let mut who_cell = Who::new(chosen::text(t, row, name));
        if let Cell::Art(art) = t.cell(row, counter) {
            who_cell = who_cell.art(art.clone());
        }
        let stats: Vec<Value> = designer.iter().map(|&column| stat(t, row, column)).collect();
        let shown = key.parse().ok().map(|template| TemplateShown {
            template,
            hour,
            stats: DESIGNER_STATS.iter().zip(&stats).zip(&designer).map(|(((key, _), value), &column)| ((*key).to_owned(), printed(value, &format_of(column)))).collect(),
        });
        let mut r = b.row(key).who(who, who_cell);
        r = match priority_badge(t, row, priority, rank) {
            Some(mark) => r.mark(badge, mark),
            None => r.blank(badge),
        };
        for (&col, value) in stat_cols.iter().zip(stats) {
            r = r.value(col, value);
        }
        r = r
            .value(fielded_col, chosen::value(t, row, fielded))
            .value(width_col, chosen::value(t, row, width))
            .value(manpower_col, chosen::value(t, row, manpower))
            .value(training_col, chosen::value(t, row, training))
            .tips(tips(t, row, &details));
        if let Some(shown) = shown {
            r = r.detail(DETAIL, &shown.subject());
        }
        if let Some(parent) = parent {
            r = r.parent(parent);
        }
        r.collect(crate::template_comparison::KIND, crate::template_comparison::TEMPLATES_OPTION.name).country(tag);
    };
    for &row in &current {
        template(&mut b, row, None);
    }
    let summary = |b: &mut TableBuilder, key: &str, label: &str, why: &str, children: &[usize]| {
        if children.is_empty() {
            return;
        }
        let na = || Value::NotApplicable(reason(why));
        let mut r = b.row(key).who(who, Who::new(known(label)).note(&children.len().to_string())).blank(badge);
        for &col in &stat_cols {
            r = r.value(col, na());
        }
        r.value(fielded_col, na()).value(width_col, na()).value(manpower_col, na()).value(training_col, na()).branch();
        for &row in children {
            template(b, row, Some(key));
        }
    };
    summary(&mut b, "status-unknown", "Status Not Recorded", unknown_why.as_deref().unwrap_or(UNKNOWN), &unknown);
    summary(&mut b, "obsolete", "Obsolete", OBSOLETE, &old);
    b.build().map_err(views::not_built)
}

fn program(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    templates(options, state, population, hour)
}

pub static TABLE: View = View {
    kind: "division-template",
    view: "default",
    title: "Division Templates",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &TEMPLATES, params: &[("count", Param::Option("countFor"))] }],
    options: &[COUNTRY, COUNT_FOR],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(program)),
};
