use std::collections::BTreeSet;

use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW};
use views::matrix::{MatrixLook, ORDER, Ranking, Status, matrix};
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::format::{Shared, format_shared, set_forms, shared_form};
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};
use widget_models::heat::{Category, MatrixModel, Ramp, Scale};
use widget_models::meter::{MeterBuilder, MeterModel, Who};

use crate::decryption::{
    COL_AMOUNT, COL_BONUS_DAYS, COL_BROKEN_AT, COL_FROM, COL_PROGRESS, COL_STARTED, COL_STATUS, COL_THRESHOLD, COL_TO, DECRYPTION, NO_ATTEMPT, STATUS_BROKEN, STATUS_DECRYPTING,
    STATUS_PAUSED,
};

pub const STARTED: &str = "Started";
pub const BROKEN: &str = "Broken";

pub const UNHELD: &str = "This country was not held at this hour.";
const NO_SLOT: &str = "This cipher's country was not recorded";

const NO_CIPHER_WORK: &str = "No Cipher Work";
const READS: &[Read] = &[Read { dataset: &DECRYPTION, params: &[] }, LABELS];
pub const ROLE: OptionSpec = OptionSpec {
    name: "role",
    label: "Country Role",
    kind: OptionKind::Choice { choices: &[("decryptor", "Decryptor"), ("target", "Target")], default: "decryptor" },
};
const CIPHER_OPTIONS: &[OptionSpec] = &[COUNTRIES, ROLE];
const TOP: OptionSpec = OptionSpec { kind: OptionKind::Count { min: 1, max: 1_500, default: None }, ..views::common::TOP };
const MATRIX_OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, ORDER, views::chart::LEGEND, views::chart::HIDDEN];

fn progress_scale() -> Scale {
    Scale::sequential(Format::WholePercent).fixed(Fixed::ZERO, Fixed::integer(100)).unit(PROGRESS)
}

const BROKEN_KEY: &str = "broken";
const PAUSED_KEY: &str = "paused";

fn categories() -> Vec<Category> {
    vec![Category::on_ramp(BROKEN_KEY, STATUS_BROKEN, Ramp::Sequential, Fixed::integer(1)), Category::new(PAUSED_KEY, STATUS_PAUSED, None)]
}

fn status_of(state: &State, row: usize) -> Option<&'static str> {
    let c = state.table.column(COL_STATUS)?;
    match state.table.cell(row, c).text().and_then(TextValue::text).map(|t| t.as_str()) {
        Some(STATUS_BROKEN) => Some(BROKEN_KEY),
        Some(STATUS_PAUSED) => Some(PAUSED_KEY),
        _ => None,
    }
}

pub const MATRIX_LOOK: MatrixLook = MatrixLook {
    value: COL_PROGRESS,
    names: &dataset::countries::COUNTRIES,
    scale: progress_scale,
    unread: NO_ATTEMPT,
    unheld: UNHELD,
    rank: None,
    facts: &[COL_STATUS, COL_STARTED, COL_BROKEN_AT],
    figure: Some(PROGRESS),
    reverse: None,
    total: None,
    drill: None,
    status: Some(Status { categories, of: status_of, value: PROGRESS }),
    round: None,
    axes: ("Decryptor", "Target"),
};

const PROGRESS: &str = "Progress";

fn day_of(value: &Value) -> TextValue {
    match (value.measured().and_then(|h| i32::try_from(h.trunc()).ok()), value) {
        (Some(hour), _) => Text::new(widget_data::date::format_day(hour)).map_or_else(|_| TextValue::NotRecorded(reason(NO_SLOT)), TextValue::Known),
        (None, Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        (None, Value::Pending(why)) => TextValue::Pending(why.clone()),
        (None, other) => TextValue::NotRecorded(other.reason().cloned().unwrap_or_else(|| reason(NO_SLOT))),
    }
}

fn by_day(value: &Value) -> TextValue {
    match (value, day_of(value)) {
        (Value::Partial { .. }, TextValue::Known(day)) => Text::new(format!("By {}", day.as_str())).map_or(TextValue::Known(day), TextValue::Known),
        (_, day) => day,
    }
}

fn dated(state: &State) -> State {
    let t = &state.table;
    let (Some(started), Some(broken)) = (t.column(COL_STARTED), t.column(COL_BROKEN_AT)) else { return state.clone() };
    let mut table = Table::new(t.columns().to_vec());
    for row in t.rows() {
        let mut cells = row.cells.clone();
        for c in [started, broken] {
            cells[c] = match &cells[c] {
                Cell::Value(Value::NotApplicable(_)) if c == broken => Cell::Empty,
                Cell::Value(v) => Cell::Text(by_day(v)),
                other => other.clone(),
            };
        }
        let _ = table.push(row.key.clone(), cells);
    }
    State { table, missing: state.missing.clone(), population: state.population.clone() }
}

pub fn project_matrix(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, views::Blocked> {
    matrix(&MATRIX_LOOK, Ranking::Traffic, options, &dated(state), beside, hour)
}

fn slot_of(cell: &Cell) -> Option<u32> {
    let v = cell.value()?.measured()?;
    (v.scale() == 0).then(|| u32::try_from(v.trunc()).ok()).flatten()
}

fn who_of(slot: u32, labels: &Labels) -> Who {
    let (name, _, art) = labels.who(u64::from(slot));
    let mut who = Who::new(name);
    if let Some(art) = art {
        who = who.art(art);
    }
    who
}

fn note_of(status: &TextValue, amount: &Value, threshold: &Value, bonus_days: &Value, form: &Shared) -> Option<TextValue> {
    if status.text().map(|t| t.as_str()) == Some(STATUS_BROKEN)
        && let Some(days) = bonus_days.measured()
    {
        let n = days.trunc();
        let word = if n == 1 { "Day" } else { "Days" };
        if let Ok(text) = Text::new(format!("{n} Bonus {word}")) {
            return Some(TextValue::Known(text));
        }
    }
    amounts(amount, threshold, form).or_else(|| threshold.reason().cloned().map(TextValue::NotRecorded))
}

fn amounts_format() -> Format {
    Format::Number(NumberFormat::new(2))
}

fn amounts(amount: &Value, threshold: &Value, form: &Shared) -> Option<TextValue> {
    let (a, t) = (amount.measured()?, threshold.measured()?);
    let fmt = amounts_format();
    let a = format_shared(a, &fmt, form).ok()?;
    let t = format_shared(t, &fmt, form).ok()?;
    Text::new(format!("{a} / {t}")).ok().map(TextValue::Known)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Decrypting,
    Paused,
    BreakUnknown,
    Broken,
}

impl Bucket {
    fn word(self) -> &'static str {
        match self {
            Bucket::Decrypting => "Decrypting",
            Bucket::Paused => "Paused",
            Bucket::BreakUnknown => "Not Known If Broken",
            Bucket::Broken => BROKEN,
        }
    }
}

struct Row {
    key: String,
    bucket: Bucket,
    owner: Who,
    owner_slot: u32,
    target: Who,
    status: TextValue,
    progress: Value,
    note: Option<TextValue>,
    short: Option<TextValue>,
    pct: Option<Fixed>,
    owner_sort: String,
    target_sort: String,
    started: TextValue,
    broke: Option<(Option<i32>, TextValue)>,
}

fn sort_key(who: &Who, fallback: &str) -> String {
    who.name.text().map(|t| t.as_str().to_owned()).unwrap_or_else(|| fallback.to_owned())
}

pub fn project_ciphers(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MeterModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let col = |name: &str| state.table.column(name).ok_or_else(|| format!("intelligence.decryption is missing column {name}"));
    let from_col = col(COL_FROM).map_err(views::not_recorded)?;
    let to_col = col(COL_TO).map_err(views::not_recorded)?;
    let progress_col = col(COL_PROGRESS).map_err(views::not_recorded)?;
    let status_col = col(COL_STATUS).map_err(views::not_recorded)?;
    let amount_col = col(COL_AMOUNT).map_err(views::not_recorded)?;
    let threshold_col = col(COL_THRESHOLD).map_err(views::not_recorded)?;
    let bonus_col = col(COL_BONUS_DAYS).map_err(views::not_recorded)?;
    let started_col = col(COL_STARTED).map_err(views::not_recorded)?;
    let broken_col = col(COL_BROKEN_AT).map_err(views::not_recorded)?;

    let labels = Labels::of(beside);
    let chosen = options.countries(COUNTRIES.name);
    let filter_slots: BTreeSet<u32> = chosen.iter().flat_map(|tag| labels.slots(tag)).filter_map(|slot| u32::try_from(slot).ok()).collect();

    let figures: Vec<widget_data::Fixed> = (0..state.table.len()).flat_map(|at| [amount_col, threshold_col].map(|c| state.table.cell(at, c).value().and_then(Value::measured))).flatten().collect();
    let forms = set_forms(&figures, &amounts_format());
    let whole = forms.first().copied().unwrap_or_else(|| shared_form(&amounts_format(), false));
    let compact = forms.iter().find(|form| form.compacted()).copied().unwrap_or(whole);
    let mut rows: Vec<Row> = Vec::new();
    for (at, row) in state.table.rows().iter().enumerate() {
        if matches!(state.table.cell(at, to_col), Cell::Empty) {
            continue;
        }
        let Some(from_slot) = slot_of(state.table.cell(at, from_col)) else { continue };
        let Some(to_slot) = slot_of(state.table.cell(at, to_col)) else { continue };
        let side = if options.choice(ROLE.name) == "target" { to_slot } else { from_slot };
        if !chosen.is_empty() && !filter_slots.contains(&side) {
            continue;
        }
        let owner = who_of(from_slot, &labels);
        let target = who_of(to_slot, &labels);
        let owner_sort = sort_key(&owner, row.key.as_str());
        let target_sort = sort_key(&target, row.key.as_str());
        let progress = state.table.cell(at, progress_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_SLOT)));
        let status = state.table.cell(at, status_col).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_SLOT)));
        let amount = state.table.cell(at, amount_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_SLOT)));
        let threshold = state.table.cell(at, threshold_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_SLOT)));
        let bonus_days = state.table.cell(at, bonus_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_SLOT)));
        let bucket = match status.text().map(|t| t.as_str()) {
            Some(STATUS_DECRYPTING) => Bucket::Decrypting,
            Some(STATUS_PAUSED) => Bucket::Paused,
            Some(STATUS_BROKEN) => Bucket::Broken,
            _ => Bucket::BreakUnknown,
        };
        let pct = progress.measured();
        let note = note_of(&status, &amount, &threshold, &bonus_days, &whole);
        let short = amounts(&amount, &threshold, &compact).filter(|short| Some(short) != note.as_ref());
        let seen = |c: usize| state.table.cell(at, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_SLOT)));
        let started = day_of(&seen(started_col));
        let broke = (bucket == Bucket::Broken).then(|| {
            let at = seen(broken_col);
            (at.measured().and_then(|h| i32::try_from(h.trunc()).ok()), day_of(&at))
        });
        rows.push(Row { key: row.key.as_str().to_owned(), bucket, owner, owner_slot: from_slot, target, status, progress, note, short, pct, owner_sort, target_sort, started, broke });
    }

    let mut b = MeterBuilder::new(hour, "Decryption", Format::WholePercent);
    let why = match chosen {
        [] => Some("No country is working on another's cipher at this date".to_owned()),
        tags => labels.names_of(tags).map(|names| format!("No cipher work involves {names} at this date")),
    };
    if let Some(why) = why {
        b.empty_because(NO_CIPHER_WORK, &why);
    }
    b.max_label("Broken At").note_label("Progress").chip_label(BROKEN);

    let sections = [
        (Bucket::Decrypting, "decrypting", "Decrypting"),
        (Bucket::Paused, "paused", "Paused"),
        (Bucket::BreakUnknown, "break-unknown", "Not known if broken"),
        (Bucket::Broken, "broken", "Cipher broken"),
    ];
    let max = Value::known(Fixed::integer(100));
    let counted = |kind: Bucket| rows.iter().filter(|r| r.bucket == kind).count();
    let mut led = false;
    for (kind, key, title) in sections {
        let mut group: Vec<&Row> = rows.iter().filter(|r| r.bucket == kind).collect();
        if group.is_empty() {
            continue;
        }
        let first = !std::mem::replace(&mut led, true);
        group.sort_by(|a, b| {
            let broke = |r: &Row| r.broke.as_ref().and_then(|(hour, _)| *hour);
            broke(b)
                .cmp(&broke(a))
                .then_with(|| a.pct.is_none().cmp(&b.pct.is_none()))
                .then_with(|| b.pct.cmp(&a.pct))
                .then_with(|| a.owner_sort.cmp(&b.owner_sort))
                .then_with(|| a.target_sort.cmp(&b.target_sort))
                .then_with(|| a.key.cmp(&b.key))
        });
        let count_text = format!("{}", group.len());
        let others: Vec<String> = sections.iter().filter(|(other, ..)| *other != kind && first).filter_map(|&(other, _, _)| Some((counted(other), other)).filter(|(n, _)| *n > 0)).map(|(n, other)| format!("{n} {}", other.word())).collect();
        let heading = b.section(key, TextValue::Known(Text::new(title).expect("fixed section title"))).count(TextValue::Known(Text::new(count_text.as_str()).expect("non-empty count")));
        if !others.is_empty() {
            heading.caption(TextValue::Known(Text::new(others.join(" \u{b7} ")).expect("counts are text")));
        }
        if kind == Bucket::Broken {
            let mut owners: Vec<u32> = Vec::new();
            for row in &group {
                if !owners.contains(&row.owner_slot) {
                    owners.push(row.owner_slot);
                }
            }
            for owner in owners {
                let line = format!("owner:{owner}");
                for row in group.iter().filter(|r| r.owner_slot == owner) {
                    let said = row.broke.as_ref().map_or_else(|| TextValue::NotRecorded(reason(NO_SLOT)), |(_, day)| day.clone());
                    let chip = b.chip(&line, &row.key, row.owner.clone(), row.target.clone(), said).fact(STARTED, row.started.clone());
                    if let Some(note) = &row.note {
                        chip.note(note.clone());
                    }
                }
            }
            continue;
        }
        for row in group {
            let mut meter = b.pair(&row.key, row.owner.clone(), row.target.clone(), row.progress.clone(), max.clone()).fact(STARTED, row.started.clone());
            if kind == Bucket::BreakUnknown {
                meter = meter.sub(row.status.clone());
            }
            if let Some(note) = &row.note {
                meter = meter.note(note.clone());
            }
            if let Some(short) = &row.short {
                meter.short_note(short.clone());
            }
        }
    }

    b.build().map_err(views::not_built)
}

pub static CIPHERS: View = View {
    kind: "decryption",
    view: "ciphers",
    title: "Decryption",
    group: "Intelligence",
    label: "Ciphers",
    family: Family::Meter,
    reads: READS,
    options: CIPHER_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Meter(project_ciphers)),
};

pub static MATRIX: View = View {
    kind: "decryption",
    view: "matrix",
    title: "Decryption",
    group: "Intelligence",
    label: "Who Reads Whom",
    family: Family::HeatMatrix,
    reads: READS,
    options: MATRIX_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::HeatMatrix(project_matrix)),
};
