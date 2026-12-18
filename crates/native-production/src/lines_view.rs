use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Direction, Format, TextValue, Value};
use widget_models::table::{Figure, Kind, TableBuilder, TableModel, TipLine, Who, Width};

use crate::designs::{DESIGN_ART, DESIGN_NAME, EQUIPMENT};
use crate::lines::{ACTIVE, COST, EFFICIENCY, LINES, MAX, MIO, MIO_ART, OUTPUT, PRIORITY, PRODUCED, REQUESTED};
use crate::organisations::filter_country_rows;


pub const EFFICIENCY_BAR: OptionSpec = OptionSpec { name: views::table::EFFICIENCY_BAR, label: "Efficiency As Bar", kind: OptionKind::Toggle { default: true } };

const OPTIONS: &[OptionSpec] = &[COUNTRY, EFFICIENCY_BAR];
const READS: &[Read] = &[Read { dataset: &LINES, params: &[("rows", views::Param::Owned(COUNTRY.name))] }];
const CHOOSE: &str = "Choose a country to see its production lines.";
const ABSENT: &str = "The recording holds no reading for this production line at this hour.";
const MISSING: &str = "Production lines were not recorded";
const EMPTY: &str = "No Production Lines";

fn lines_table(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let filtered = filter_country_rows(state, tag)?;
    let t = &filtered.table;
    let column = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let absent = reason(ABSENT);
    let value = |row: usize, at: usize| t.cell(row, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()));
    let text = |row: usize, at: usize| match t.cell(row, at) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(absent.clone()),
    };
    let format = |at: usize| t.columns()[at].format.clone();
    let (name, art, equipment) = (column(DESIGN_NAME.key).map_err(views::not_recorded)?, column(DESIGN_ART.key).map_err(views::not_recorded)?, column(EQUIPMENT.key).map_err(views::not_recorded)?);
    let (active, requested, max) = (column(ACTIVE.key).map_err(views::not_recorded)?, column(REQUESTED.key).map_err(views::not_recorded)?, column(MAX.key).map_err(views::not_recorded)?);
    let (efficiency, output, produced) = (column(EFFICIENCY.key).map_err(views::not_recorded)?, column(OUTPUT.key).map_err(views::not_recorded)?, column(PRODUCED.key).map_err(views::not_recorded)?);
    let (cost, mio, mio_art, priority) = (column(COST.key).map_err(views::not_recorded)?, column(MIO.key).map_err(views::not_recorded)?, column(MIO_ART.key).map_err(views::not_recorded)?, column(PRIORITY.key).map_err(views::not_recorded)?);
    let bar = if options.toggle(EFFICIENCY_BAR.name) { Kind::Track } else { Kind::Figure };
    let mut b = TableBuilder::new(hour);
    let first = b.who("item", "Equipment").pinned().width(Width::Cut).id();
    let factories = b.figure_as(ACTIVE.key, &format!("{} / {}", ACTIVE.label, REQUESTED.label), format(active), Kind::OutOf).short(ACTIVE.label).absent(absent.clone()).id();
    let eff = b.figure_as(EFFICIENCY.key, EFFICIENCY.label, format(efficiency), bar).priority(1).absent(absent.clone()).id();
    let out = b.figure(OUTPUT.key, OUTPUT_HEAD, format(output)).unit("Units").short("Output").priority(3).bars().absent(absent.clone()).id();
    let made = b.figure(PRODUCED.key, PRODUCED.label, format(produced)).unit("Units").priority(2).bars().absent(absent.clone()).id();
    let ic = b.figure(COST.key, COST.label, format(cost)).unit("IC").optional().bars().absent(absent.clone()).id();
    let org = b.who(MIO.key, "Industrial Organisation").optional().id();
    let rank = b.figure(PRIORITY.key, PRIORITY.label, format(priority)).optional().absent(absent.clone()).id();
    b.sort(factories, Direction::Descending).media_rows().noun("Line", "Lines");
    for i in 0..t.len() {
        let key = t.rows()[i].key.as_str();
        let mut design = Who::new(text(i, name)).sub(text(i, equipment));
        if let Cell::Art(a) = t.cell(i, art) {
            design = design.art(a.clone());
        }
        let mut organisation = Who::new(text(i, mio));
        if let Cell::Art(a) = t.cell(i, mio_art) {
            organisation = organisation.art(a.clone());
        }
        let (have, want) = (value(i, active), value(i, requested));
        let assigned = Figure { of: short(&have, &want).then_some(want), tips: vec![TipLine::value(MAX.label, value(i, max), Format::Integer)].into(), ..Figure::of(have) };
        b.row(key)
            .who(first, design)
            .figure(factories, assigned)
            .figure(eff, Figure::of(value(i, efficiency)).bar(fraction(&value(i, efficiency))))
            .value(out, value(i, output))
            .value(made, value(i, produced))
            .value(ic, value(i, cost))
            .who(org, organisation)
            .value(rank, value(i, priority));
    }
    if t.len() == 0 {
        b.empty(EMPTY);
    }
    let model = b.build().map_err(|e| e.to_string()).map_err(views::not_recorded)?;
    let total = views::table::column_total(&filtered, ACTIVE.key, Format::Integer, FACTORIES);
    Valid::new(model.into_model().totalled(total)).map_err(views::not_built)
}

const FACTORIES: &str = "Factories";
const OUTPUT_HEAD: &str = "Output/Week";

fn short(have: &Value, want: &Value) -> bool {
    !matches!((have.measured(), want.measured()), (Some(have), Some(want)) if have >= want)
}

fn fraction(percent: &Value) -> Value {
    let (zero, one) = (widget_data::Fixed::integer(0), widget_data::Fixed::integer(1));
    match percent.measured().and_then(|p| widget_data::Fixed::new(p.units(), p.scale().checked_add(2)?).ok()) {
        Some(f) if f.is_negative() => Value::known(zero),
        Some(f) if f > one => Value::known(one),
        Some(f) => Value::known(f),
        None => Value::NotApplicable(reason(ABSENT)),
    }
}

pub static DEFAULT: View = View {
    kind: "production-lines",
    view: "default",
    title: "Production Lines",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(lines_table)),
};
