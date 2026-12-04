use std::collections::BTreeSet;

use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW};
use views::matrix::{Chosen, MatrixLook, matrix_of};
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_core::format::{FormatOptions, format_value};
use widget_core::model::{Cell, Valid};
use widget_core::{Fixed, Format, NumberFormat, Text, TextValue, Value};
use widget_heat::{MatrixModel, Scale};
use widget_meter::{MeterBuilder, MeterModel, Who};

use crate::decryption::{
    COL_AMOUNT, COL_BONUS_DAYS, COL_FROM, COL_PROGRESS, COL_STATUS, COL_THRESHOLD, COL_TO, DECRYPTION, NO_ATTEMPT, STATUS_BROKEN, STATUS_DECRYPTING, STATUS_PAUSED,
};

pub const UNHELD: &str = "No country holds this tag at this hour.";
const NO_SLOT: &str = "The cipher's country slot was not recorded";

const READS: &[Read] = &[Read { dataset: &DECRYPTION, params: &[] }, LABELS];
pub const ROLE: OptionSpec = OptionSpec {
    name: "role",
    label: "Country role",
    kind: OptionKind::Choice { choices: &[("decryptor", "Decryptor"), ("target", "Target")], default: "decryptor" },
};
const CIPHER_OPTIONS: &[OptionSpec] = &[COUNTRIES, ROLE];
const MATRIX_OPTIONS: &[OptionSpec] = &[FOLLOW, COUNTRIES, ROLE];

fn progress_scale() -> Scale {
    Scale::sequential(Format::WholePercent).fixed(Fixed::ZERO, Fixed::integer(100))
}

pub const MATRIX_LOOK: MatrixLook = MatrixLook {
    value: COL_PROGRESS,
    names: &dataset::countries::COUNTRIES,
    corner: "Reads",
    own: "Self",
    scale: progress_scale,
    unread: NO_ATTEMPT,
    unheld: UNHELD,
    rank: None,
    facts: &[],
};

pub fn project_matrix(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    let chosen = if options.choice(ROLE.name) == "target" { Chosen::Columns } else { Chosen::Rows };
    matrix_of(&MATRIX_LOOK, chosen, options, state, beside, hour)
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

fn note_of(status: &TextValue, amount: &Value, threshold: &Value, bonus_days: &Value) -> Option<TextValue> {
    if status.text().map(|t| t.as_str()) == Some(STATUS_BROKEN)
        && let Some(days) = bonus_days.measured()
    {
        let n = days.trunc();
        let word = if n == 1 { "day" } else { "days" };
        if let Ok(text) = Text::new(format!("{n} bonus {word}")) {
            return Some(TextValue::Known(text));
        }
    }
    let fmt = Format::Number(NumberFormat::new(2));
    let opts = FormatOptions::default();
    if amount.measured().is_some() && threshold.measured().is_some() {
        let a = format_value(amount, &fmt, &opts).ok()?.drawn;
        let t = format_value(threshold, &fmt, &opts).ok()?.drawn;
        return Text::new(format!("{a} / {t}")).ok().map(TextValue::Known);
    }
    threshold.reason().cloned().map(TextValue::NotRecorded)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Decrypting,
    Paused,
    BreakUnknown,
    Broken,
}

struct Row {
    key: String,
    bucket: Bucket,
    owner: Who,
    target: Who,
    status: TextValue,
    progress: Value,
    note: Option<TextValue>,
    pct: Option<Fixed>,
    owner_sort: String,
    target_sort: String,
}

fn sort_key(who: &Who, fallback: &str) -> String {
    who.name.text().map(|t| t.as_str().to_owned()).unwrap_or_else(|| fallback.to_owned())
}

pub fn project_ciphers(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MeterModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let col = |name: &str| state.table.column(name).ok_or_else(|| format!("intelligence.decryption is missing column {name}"));
    let from_col = col(COL_FROM)?;
    let to_col = col(COL_TO)?;
    let progress_col = col(COL_PROGRESS)?;
    let status_col = col(COL_STATUS)?;
    let amount_col = col(COL_AMOUNT)?;
    let threshold_col = col(COL_THRESHOLD)?;
    let bonus_col = col(COL_BONUS_DAYS)?;

    let labels = Labels::of(beside);
    let chosen = options.countries(COUNTRIES.name);
    let filter_slots: BTreeSet<u32> = chosen.iter().flat_map(|tag| labels.slots(tag)).filter_map(|slot| u32::try_from(slot).ok()).collect();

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
        let note = note_of(&status, &amount, &threshold, &bonus_days);
        rows.push(Row { key: row.key.as_str().to_owned(), bucket, owner, target, status, progress, note, pct, owner_sort, target_sort });
    }

    let mut b = MeterBuilder::new(hour, "Decryption", Format::WholePercent);
    b.max_label("Broken").note_label("Progress");

    let sections = [
        (Bucket::Decrypting, "decrypting", "Decrypting"),
        (Bucket::Paused, "paused", "Paused"),
        (Bucket::BreakUnknown, "break-unknown", "Not known if broken"),
        (Bucket::Broken, "broken", "Cipher broken"),
    ];
    let max = Value::known(Fixed::integer(100));
    for (kind, key, title) in sections {
        let mut group: Vec<&Row> = rows.iter().filter(|r| r.bucket == kind).collect();
        if group.is_empty() {
            continue;
        }
        group.sort_by(|a, b| {
            a.pct
                .is_none()
                .cmp(&b.pct.is_none())
                .then_with(|| b.pct.cmp(&a.pct))
                .then_with(|| a.owner_sort.cmp(&b.owner_sort))
                .then_with(|| a.target_sort.cmp(&b.target_sort))
                .then_with(|| a.key.cmp(&b.key))
        });
        let count_text = format!("{}", group.len());
        b.section(key, TextValue::Known(Text::new(title).expect("fixed section title")))
            .count(TextValue::Known(Text::new(count_text.as_str()).expect("non-empty count")));
        for row in group {
            let meter = b.pair(&row.key, row.owner.clone(), row.target.clone(), row.progress.clone(), max.clone()).sub(row.status.clone());
            if let Some(note) = &row.note {
                meter.note(note.clone());
            }
        }
    }

    b.build().map_err(|e| e.to_string())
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
    label: "Who reads whom",
    family: Family::HeatMatrix,
    reads: READS,
    options: MATRIX_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::HeatMatrix(project_matrix)),
};
