use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Direction, Format, TextValue, Value};
use widget_models::table::{Detail, TableBuilder, TableModel, TipLine, Tone, Who};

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
pub(crate) const NO_DESIGNER_STATS: &str = "The recording holds no division designer stats for templates";

pub(crate) const DESIGNER_STATS: [(&str, &str); 26] = [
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
const RECORDED_NARROWING: [u16; 3] = [3, 4, 5];

enum Status {
    Current,
    Obsolete,
    Unknown(String),
}

const RULES: [(&str, &str, &str); 4] = [
    ("locked", "Locked", "Locked"),
    ("recruits", "Recruits Regardless of Manpower", "Ignore MP"),
    ("new-equipment", "Accepts New Equipment", "New Equip."),
    ("foreign-equipment", "Accepts Foreign Equipment", "Foreign Equip."),
];

fn permission(value: Value) -> TextValue {
    match value {
        Value::Zero => known("No"),
        Value::Known(_) => known("Yes"),
        Value::NotRecorded(why) | Value::Partial { reason: why, .. } => TextValue::NotRecorded(why),
        Value::NotApplicable(why) => TextValue::NotApplicable(why),
        Value::Pending(why) => TextValue::Pending(why),
    }
}

fn tips(t: &Table, row: usize, [line, support, since]: [usize; 3]) -> Vec<TipLine> {
    let mut tips = Vec::new();
    for (column, label) in [(line, "Line Battalions"), (support, "Support Companies")] {
        let text = chosen::text(t, row, column);
        if !matches!(text, TextValue::NotApplicable(_)) {
            let group = TipLine::text(label, text).strong();
            tips.push(if tips.is_empty() { group.divider() } else { group });
        }
    }
    if let Some(hour) = chosen::number(t, row, since).and_then(|hour| i32::try_from(hour).ok()) {
        tips.push(TipLine::text("Obsolete Since", known(&format_day(hour))).divider());
    }
    tips
}

fn stat(t: &Table, row: usize, column: Option<usize>) -> Value {
    column.map_or_else(|| Value::NotRecorded(reason(NO_DESIGNER_STATS)), |column| chosen::value(t, row, column))
}

pub struct TemplateShown {
    pub template: u64,
    pub hour: i32,
    pub stats: Vec<(String, Result<String, String>)>,
}

pub(crate) fn designer(t: &Table, row: usize, hour: i32) -> Option<Detail> {
    let template = t.rows()[row].key.as_str().parse().ok()?;
    let stats = DESIGNER_STATS.iter().map(|&(key, _)| {
        let column = t.column(key);
        let format = column.map_or(&Format::Decimal1, |c| &t.columns()[c].format);
        let value = crate::template_stats::printed(&stat(t, row, column), format, NO_DESIGNER_STATS);
        (key.to_owned(), value)
    }).collect();
    let shown = TemplateShown { template, hour, stats };
    Some(Detail { detail: DETAIL.into(), name: "Division Designer".into(), subject: shown.subject().into() })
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
    let training = at("training-time").map_err(views::not_recorded)?;
    let details = [at("line").map_err(views::not_recorded)?, at("support").map_err(views::not_recorded)?, at("obsolete-since").map_err(views::not_recorded)?];
    let designer: Vec<Option<usize>> = DESIGNER_STATS.iter().map(|(key, _)| t.column(key)).collect();
    let format_of = |column: Option<usize>| column.map_or(Format::Decimal1, |column| t.columns()[column].format.clone());
    let mut rows = chosen::rows(t, country, tag)?;
    rows.sort_by_key(|&row| (chosen::number(t, row, ordinal).is_none(), chosen::number(t, row, ordinal), t.rows()[row].key.as_str().parse::<u64>().ok()));
    let designed = rows.iter().any(|&row| designer.iter().flatten().any(|&column| t.cell(row, column).value().and_then(Value::measured).is_some()));
    let mut b = TableBuilder::new(hour);
    b.noun("Template", "Templates").media_rows();
    let who = b.who("template", "Template").pinned().trim_art().id();
    let badge = b.text("priority", "Priority").priority(6).tone(Tone::Secondary).id();
    let stat_cols: Vec<_> = DESIGNER_STATS
        .iter()
        .zip(&designer)
        .enumerate()
        .map(|(index, ((key, label), &column))| {
            let col = b.figure(key, label, format_of(column)).absent(chosen::absent());
            match NARROWING.get(index).filter(|_| designed) {
                Some(&narrowing) => col.priority(narrowing).id(),
                None => col.optional().id(),
            }
        })
        .collect();
    let fielded_col = b.figure("fielded", "Fielded", Format::Integer).short("Divs").priority(FIELDED_PRIORITY).keep().absent(chosen::absent()).id();
    let recorded = |b: &mut TableBuilder, key: &str, label: &str, short: &str, format: Format, unit: Option<&str>, narrowing: u16| {
        let mut col = b.figure(key, label, format).short(short).absent(chosen::absent());
        if let Some(unit) = unit {
            col = col.unit(unit);
        }
        if designed { col.optional().id() } else { col.priority(narrowing).id() }
    };
    let width_col = recorded(&mut b, "width", "Combat Width", "CW", Format::Width, None, RECORDED_NARROWING[0]);
    let manpower_col = recorded(&mut b, "manpower", "Manpower", "MP", Format::Integer, None, RECORDED_NARROWING[1]);
    let training_col = recorded(&mut b, "training-time", "Training Time", "Training", Format::Integer, Some("Days"), RECORDED_NARROWING[2]);
    let rules = RULES.map(|(key, label, short)| (b.text(key, label).short(short).manual().id(), t.column(key)));
    b.sort(fielded_col, Direction::Descending);
    if let Some(why) = chosen::withheld(population, "template") {
        b.warn(&why);
    }
    if rows.is_empty() {
        b.empty("No Division Templates");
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
        let mut r = b.row(key).who(who, who_cell).text(badge, chosen::text(t, row, priority));
        for (&col, value) in stat_cols.iter().zip(stats) {
            r = r.value(col, value);
        }
        for (col, source) in rules {
            let value = source.map_or_else(|| TextValue::NotRecorded(chosen::absent()), |column| permission(chosen::value(t, row, column)));
            r = r.text(col, value);
        }
        r = r
            .value(fielded_col, chosen::value(t, row, fielded))
            .value(width_col, chosen::value(t, row, width))
            .value(manpower_col, chosen::value(t, row, manpower))
            .value(training_col, chosen::value(t, row, training))
            .tips(tips(t, row, details));
        if let Some(detail) = self::designer(t, row, hour) {
            r = r.detail(&detail.detail, &detail.name, &detail.subject);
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
        let mut r = b.row(key).who(who, Who::new(known(label)).note(&children.len().to_string())).text(badge, TextValue::NotApplicable(reason(why)));
        for &col in &stat_cols {
            r = r.value(col, na());
        }
        for (col, _) in rules {
            r = r.text(col, TextValue::NotApplicable(reason(why)));
        }
        r.value(fielded_col, na()).value(width_col, na()).value(manpower_col, na()).value(training_col, na()).branch();
        for &row in children {
            template(b, row, Some(key));
        }
    };
    summary(&mut b, "status-unknown", widget_data::missing::BLANK_VALUE, unknown_why.as_deref().unwrap_or(UNKNOWN), &unknown);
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
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &TEMPLATES, params: &[("count", Param::Option("countFor"))] }],
    options: &[COUNTRY, COUNT_FOR],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(program)),
};
