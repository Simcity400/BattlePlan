use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::rows::reason;
use game_model::calendar::{month_abbreviation, month_first_hour, month_index, month_last_hour, month_year};
use views::common::COUNTRY;
use views::series::{HISTORICAL_HOLDERS, Labels};
use views::{Base, Beside, Blocked, Choose, Family, Options, Population, Program, Read, View, WindowSide};
use widget_data::drill::Into as DrillInto;
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Bound, Drillable, Fixed, Format, NumberFormat, Percent, TextValue, Value};
use widget_models::table::model::{Summary, SummaryPart};
use widget_models::table::{BarsMode, Density, Figure, Segment, TableBuilder, TableModel, TipLine, Who};

use crate::battles_log::{ATTACKERS, BATTLES_LOG, DATE, DEFENDERS, ONGOING, RESULT};
use crate::losses_month_totals::LOSSES_MONTH_TOTALS;
use crate::losses_months::ABSENT;
use crate::losses_months_view::{MANPOWER, PROMPT};

const CAUSES: [(&str, &str); 3] = [("ground", "Ground Forces"), ("air", "Aircraft"), ("navy", "Navy")];
const TITLE: &str = "Army Casualties";
const NO_BATTLES: &str = "The land battle log is unavailable.";
const NO_OPPONENTS: &str = "No opposing countries were identified in the recorded land battles for this period.";

pub static DEFAULT: View = View {
    kind: "army-casualties",
    view: "default",
    title: TITLE,
    label: "Campaign",
    family: Family::Table,
    reads: &[Read { dataset: &LOSSES_MONTH_TOTALS, params: &[] }, HISTORICAL_HOLDERS, Read { dataset: &BATTLES_LOG, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: PROMPT }),
    program: Program::Table(project),
};

fn sum<'a>(values: impl IntoIterator<Item = &'a Value>) -> Value {
    match Value::sum(values) {
        // Missing combat log entries can only add casualties to the recorded count.
        Ok(Value::Partial { value, reason, .. }) => Value::partial(value, reason, Bound::AtLeast),
        Ok(count) => count,
        Err(_) => Value::NotRecorded(reason("The total is too large to display.")),
    }
}

// Keep a lower bound of zero through addition. It conveys no count on its own.
fn shown_count(count: Value) -> Value {
    match count {
        Value::Partial { value, reason, .. } if value.is_zero() => Value::NotRecorded(reason),
        _ => count,
    }
}

fn paint(i: usize) -> Paint {
    Paint::Series(widget_data::series::slot_named(CAUSES[i].0))
}

struct Period {
    first: i32,
    last: i32,
    losses: [Value; 3],
    opponents: BTreeMap<u64, (usize, i32)>,
}

impl Period {
    fn total(&self) -> Value {
        sum(&self.losses)
    }

    fn quiet(&self) -> bool {
        self.opponents.is_empty() && self.losses.iter().all(Value::is_zero)
    }

    fn flags(&self, labels: &Labels) -> Vec<Who> {
        let mut opponents: Vec<_> = self.opponents.iter().collect();
        opponents.sort_by_key(|(_, (count, _))| std::cmp::Reverse(*count));
        opponents.into_iter().map(|(&slot, &(count, at))| {
            let (name, paint, art) = labels.who_at(slot, at);
            let battles = if count == 1 { "battle" } else { "battles" };
            Who { art, paint, ..Who::new(name).note(&format!("{count} recorded {battles}")) }
        }).collect()
    }

    fn label(&self, monthly: bool) -> String {
        let label = |at| {
            let (year, month) = month_year(at);
            if monthly { month_abbreviation(month).to_owned() } else { year.to_string() }
        };
        let first = label(self.first);
        let last = label(self.last);
        if first == last { first } else { format!("{first}–{last}") }
    }
}

fn members(cell: &Cell) -> impl Iterator<Item = u64> + '_ {
    cell.text().and_then(TextValue::text).into_iter().flat_map(|s| s.as_str().split(',')).filter_map(|s| s.parse().ok())
}

fn record_opponents(periods: &mut BTreeMap<i32, Period>, page: &dataset::log_read::Page, slot: u64, monthly: bool) {
    let bucket = |at| if monthly { month_index(at) } else { month_year(month_index(at)).0 };
    for row in &page.rows {
        let battle = &row.occurrence;
        let side = |column: usize| members(&battle.cells[column]).any(|country| country == slot);
        let enemy = match (side(ATTACKERS), side(DEFENDERS)) {
            (true, false) => DEFENDERS,
            (false, true) => ATTACKERS,
            _ => continue,
        };
        let start = battle.cells[DATE].int().and_then(|date| i32::try_from(date).ok()).unwrap_or(battle.born);
        let ongoing = battle.cells[RESULT].text().and_then(TextValue::text).is_some_and(|s| s.as_str() == ONGOING);
        let end = if ongoing { page.hour } else { battle.amended.unwrap_or(battle.born) };
        if start > end {
            continue;
        }
        for (_, period) in periods.range_mut(bucket(start)..=bucket(end)) {
            let at = start.max(month_first_hour(period.first));
            for opponent in members(&battle.cells[enemy]) {
                let entry = period.opponents.entry(opponent).or_insert((0, at));
                entry.0 += 1;
                entry.1 = entry.1.max(at);
            }
        }
    }
}

fn year_step(year: i32) -> DrillInto {
    let name: Arc<str> = year.to_string().into();
    DrillInto { ids: vec![name.clone()], title: Arc::from(TITLE), name, view: None }
}

fn fraction(part: &Value, total: &Value) -> Value {
    let overflow = || Value::NotRecorded(reason("The share is too large to display."));
    let Ok(share) = part.share(total) else { return overflow() };
    let ratio = match share.reading() {
        Ok(ratio) => ratio,
        Err(absent) => return absent.into(),
    };
    let Some(scaled) = ratio.numerator().checked_mul(1_000_000_000) else { return overflow() };
    let Ok(value) = Fixed::new(scaled / ratio.denominator(), 9) else { return overflow() };
    match share {
        Value::Partial { reason, bound, .. } => Value::partial(value, reason, bound),
        _ => Value::known(value),
    }
}

fn project(options: &Options, state: &dataset::State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, Blocked> {
    views::recorded(state)?;
    let slot = views::months::slot_at(options, beside, hour)?.ok_or_else(|| views::not_recorded(ABSENT))?;
    let (parts, mut months, unread) = views::months::parts_of(&MANPOWER, &[state], slot, i32::MIN, month_index(hour));
    if parts.is_empty() && let Some(why) = unread {
        return Err(views::not_recorded(why));
    }
    let mut table = TableBuilder::new(hour);
    table.title(TITLE).product_order().density(Density::Comfortable).bars(BarsMode::Off).empty(MANPOWER.nothing);
    let selected = options.drill().and_then(|path| path.path.first()?.parse::<i32>().ok());
    let monthly = selected.is_some();
    let period = table.text("period", if monthly { "Month" } else { "Year" }).unsortable().keep().fixed().id();
    let opponents = table.flags("opponents", "Opponents Faced").short("Opponents").flags_only().fixed().id();
    let lost = table.figure("lost", "Casualties", Format::Integer).grow().keep().id();
    let share = table.figure("share", "Share", Format::Number(NumberFormat::new(1).percent(Percent::Fraction))).fixed().id();
    let mut drill = Drillable::default();
    if let Some(year) = selected {
        drill.trail.push(year_step(year));
        months.retain(|&month| month_year(month).0 == year);
    }
    let (Some(&start), Some(&end)) = (months.first(), months.last()) else {
        if monthly { table.empty("No Recorded Months In This Year"); }
        table.drill(drill);
        return table.build().map_err(views::not_built);
    };
    let mut periods = BTreeMap::new();
    let sources = CAUSES.map(|(key, _)| parts.iter().find(|part| part.key == key));
    for group in months.chunk_by(|&a, &b| !monthly && month_year(a).0 == month_year(b).0) {
        let first = group[0];
        let last = group[group.len() - 1];
        let key = if monthly { first } else { month_year(first).0 };
        let losses = sources.map(|source| sum(group.iter().filter_map(|month| source?.months.get(month))));
        periods.insert(key, Period { first, last, losses, opponents: BTreeMap::new() });
    }
    let mut first = month_first_hour(start);
    let last = month_last_hour(end).min(hour);
    let battles = beside.window(&BATTLES_LOG);
    if let Some(WindowSide::Read(slice)) = battles {
        first = first.max(slice.window.first);
        let stepped;
        let page = match &slice.window.base {
            Base::Log(page) if page.hour == hour => page.as_ref(),
            _ => {
                stepped = views::log::page(slice, hour).map_err(views::not_recorded)?;
                &stepped
            }
        };
        record_opponents(&mut periods, page, slot, monthly);
    }
    let totals = std::array::from_fn::<_, 3, _>(|i| sum(periods.values().map(|p| &p.losses[i])));
    let total = shown_count(sum(&totals));
    let summary = Summary {
        first, last, unit: "Casualties".into(), total: total.clone(),
        parts: totals.into_iter().enumerate().map(|(i, value)| SummaryPart { label: CAUSES[i].1.into(), value: shown_count(value), paint: paint(i) }).collect(),
    };
    let peak = periods.values().filter_map(|p| p.total().measured()).max().map(Value::known).unwrap_or(Value::Zero);
    let labels = Labels::of(beside);
    let mut rows = periods.into_iter().peekable();
    while let Some((key, mut p)) = rows.next() {
        if p.quiet() {
            while let Some((_, next)) = rows.next_if(|(_, next)| next.quiet() && next.first == p.last + 1) {
                p.last = next.last;
            }
        } else if !monthly {
            drill.parts.push((key.to_string().into(), year_step(key)));
        }
        let amount = shown_count(p.total());
        let segments = if amount.measured().is_some() {
            p.losses.iter().enumerate().map(|(i, value)| {
                Segment { share: fraction(value, &peak).measured().unwrap_or(Fixed::ZERO), paint: paint(i), hatched: false }
            }).collect()
        } else {
            Vec::new()
        };
        let tips = p.losses.iter().enumerate().map(|(i, value)| TipLine::value(CAUSES[i].1, shown_count(value.clone()), Format::Integer)).collect();
        let ratio = fraction(&amount, &total);
        let row = table.row(&key.to_string())
            .label(period, &p.label(monthly))
            .figure(lost, Figure::of(amount).strong().split(segments))
            .value(share, ratio)
            .tips(tips);
        let row = match battles {
            Some(WindowSide::Read(_)) if p.opponents.is_empty() && !p.quiet() => row.flags_missing(opponents, reason(NO_OPPONENTS)),
            Some(WindowSide::Read(_)) => row.flags(opponents, p.flags(&labels)),
            _ => row.flags_missing(opponents, reason(NO_BATTLES)),
        };
        if p.quiet() {
            row.muted();
        }
    }
    table.summary(summary).drill(drill);
    table.build().map_err(views::not_built)
}
