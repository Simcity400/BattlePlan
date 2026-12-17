use crate::map_open::MapSide;
use viewer_layer_core::playhead_host::{details, mirror::{Mirror, Mirrors}};
use viewer_layer_core::{layers::Layer, vision::Vision};
use viewer_layers_forces::{aircraft::Aircraft, orders::Orders, units::Units};
use viewer_layers_infrastructure::{intel::Intel, strikes::Strikes, trains::Trains};
use viewer_layers_political::labels::Labels;
use replay_data::rows::{Field, NativeValue, Opaque, Recorded, ShipCounterInputs, TableId, WeatherDisplay};
use std::io;
use viewer_foundation::tables::{
    DISPLAY_NOT_RECORDED,
    DISPLAY_UNAVAILABLE,
    Limitations,
    RowFacts,
    Seen,
    Statuses,
    table_limitations,
};

pub const NOT_GIVEN: &str = "Map limitations: not given at the playback head: ";

struct Head<'a> {
    side: &'a MapSide,
    hour: replay_data::Hour,
}

impl Statuses for Head<'_> {
    fn seen(&self, table: TableId) -> Seen {
        details::seen_in(self.side.parts().map(|(mirrors, _)| mirrors), table, self.hour)
    }
}

fn column(table: TableId, field: &str) -> Option<usize> {
    (0..).map_while(|column| table.field_name(column).map(|name| (column, name))).find(|&(_, name)| name == field).map(|(column, _)| column)
}

fn rows_of<'a>(mirrors: Option<&'a Mirrors>, table: TableId, columns: &[usize]) -> io::Result<Option<&'a Mirror>> {
    if let Some(rows) = mirrors.and_then(|mirrors| mirrors.get(table)).filter(|rows| {
        rows.complete() && columns.iter().all(|&column| rows.holds(column))
    }) {
        return Ok(rows.rows().next().is_some().then_some(rows));
    }
    Err(io::Error::other(details::NOT_READ_BY_THE_MAP))
}

fn columns_of<'m, const N: usize>(mirrors: Option<&'m Mirrors>, table: TableId, fields: [&str; N], line: &str, missing: &mut Vec<String>) -> Option<(&'m Mirror, [usize; N])> {
    let mut columns = [0; N];
    for (at, field) in fields.into_iter().enumerate() {
        columns[at] = column(table, field)?;
    }
    match rows_of(mirrors, table, &columns) {
        Ok(rows) => rows.map(|rows| (rows, columns)),
        Err(error) => {
            missing.push(format!("{NOT_GIVEN}{line}: {error}"));
            None
        }
    }
}

fn decoded<T: NativeValue>((cell, format): (Option<&[u8]>, u16)) -> io::Result<T> {
    let field = match cell {
        Some(bytes) => Field::Opaque(Opaque::Encoded(bytes, format)),
        None => Field::NotRecorded,
    };
    T::from_field(field)
}

fn facts(side: &MapSide) -> (RowFacts, Vec<String>) {
    let mirrors = side.parts().map(|(mirrors, _)| mirrors);
    let mut missing = Vec::new();
    let count = |(rows, [column]): (&Mirror, [usize; 1])| rows.rows().filter(|&slot| rows.raw_cell(column, slot).is_some_and(|value| value != 0)).count();
    let unreadable_naval_bases = columns_of(mirrors, TableId::NavalBases, ["countries_unreadable"], "Field Naval base access lists", &mut missing).map_or(0, count);
    let unreadable_templates = columns_of(mirrors, TableId::DivisionTemplateIcons, ["model_unreadable"], "Field Division template model inputs", &mut missing).map_or(0, count);
    let ship_counters = columns_of(mirrors, TableId::ShipModels, ["counter"], "Field ShipModels formation", &mut missing).and_then(|(rows, [column])| {
        match rows.rows().try_fold(true, |all, slot| {
            decoded::<Option<ShipCounterInputs>>((rows.list_cell(column, slot).value(), rows.format())).map(|counter| all && counter.is_some())
        }) {
            Ok(all) => Some(all),
            Err(error) => {
                missing.push(format!("{NOT_GIVEN}Field ShipModels formation: ShipModels.counter could not be read: {error}"));
                None
            }
        }
    });
    let weather = columns_of(mirrors, TableId::WeatherRegions, ["light_rain", "heavy_rain", "snow", "blizzard", "sandstorm"], "Field weather particle presentation", &mut missing)
        .is_some_and(|(rows, columns)| rows.rows().any(|slot| columns.iter().any(|&column| rows.raw_cell(column, slot).is_some_and(|value| value != 0))));
    let mut display_missing = Vec::new();
    let weather_display = columns_of(mirrors, TableId::WeatherProvinces, ["display"], "Field WeatherProvinces.display", &mut display_missing).map(|(rows, [column])| {
        match rows.slot(0).map(|slot| decoded::<Recorded<Option<WeatherDisplay>>>((rows.list_cell(column, slot).value(), rows.format()))) {
            Some(Ok(Recorded::Value(Some(_)))) => None,
            Some(Ok(Recorded::NotRecorded)) => Some(DISPLAY_NOT_RECORDED),
            _ => Some(DISPLAY_UNAVAILABLE),
        }
    });
    if !display_missing.is_empty() {
        missing.extend(display_missing);
        missing.push(format!("{NOT_GIVEN}Field Winter grading: it requires the recording's WeatherProvinces.display"));
    }
    let mut present = |table, line| match rows_of(mirrors, table, &[]) {
        Ok(rows) => rows.is_some(),
        Err(error) => {
            missing.push(format!("{NOT_GIVEN}{line}: {error}"));
            false
        }
    };
    let facts = RowFacts {
        unreadable_naval_bases,
        divisions: present(TableId::Divisions, "Field Counter presentation"),
        task_forces: present(TableId::TaskForces, "Field Naval counter presentation"),
        unreadable_templates,
        ship_counters,
        weather,
        weather_display,
    };
    (facts, missing)
}

fn drawn<'a, T: 'static>(side: &MapSide, layers: &'a [Box<dyn Layer>], name: &str) -> Option<&'a T> {
    if !side.draws(name) {
        return None;
    }
    layers.iter().find(|layer| layer.name() == name)?.any().downcast_ref::<T>()
}

fn raid_notes(side: &MapSide) -> Option<std::sync::Arc<Vec<String>>> {
    let layers = side.parts().map(|(_, layers)| layers)?;
    let ours = drawn::<Vision>(side, layers, "vision").and_then(Vision::ours)?;
    viewer_layers_political::scripts::notes(side, ours)
}

fn made(side: &MapSide, head: &Head<'_>, raids: &[String], (facts, missing): &(RowFacts, Vec<String>)) -> Vec<String> {
    let mut lines = table_limitations(head, facts).into_lines();
    lines.extend_from_slice(missing);
    let Some((_, layers)) = side.parts() else { return lines };
    if let Some(trains) = drawn::<Trains>(side, layers, "trains") {
        lines.extend(trains.notes(head));
    }
    if let Some(aircraft) = drawn::<Aircraft>(side, layers, "aircraft") {
        lines.extend(viewer_layers_forces::aircraft::notes(aircraft, head));
    }
    if drawn::<Units>(side, layers, "units").is_some_and(Units::drawn) {
        let mut out = Limitations::default();
        out.note_point_lights();
        lines.extend(out.into_lines());
    }
    if let Some(strikes) = drawn::<Strikes>(side, layers, "strikes") {
        lines.extend_from_slice(strikes.notes());
    }
    let vision = drawn::<Vision>(side, layers, "vision");
    let notes = vision.and_then(Vision::notes);
    if let Some(vision) = vision {
        match notes {
            Some(notes) => lines.extend_from_slice(notes.perspective()),
            None => lines.push(format!("{NOT_GIVEN}Viewing country: the vision layer refuses the hour: {}", vision.refused().unwrap_or_default())),
        }
    }
    if let Some(orders) = drawn::<Orders>(side, layers, "orders") {
        lines.extend_from_slice(orders.notes());
    }
    lines.extend_from_slice(raids);
    if let Some(notes) = notes {
        lines.extend(notes.sight(head));
        if notes.fog_drawn() {
            match drawn::<Intel>(side, layers, "intel") {
                Some(intel) => lines.extend(notes.fog_of_war(intel.map().2)),
                None => lines.push(format!("{NOT_GIVEN}Fog of war: the map cells it covers are counted by the intel layer, which is not drawn")),
            }
        }
        lines.extend_from_slice(notes.truncated());
    }
    if let Some(labels) = drawn::<Labels>(side, layers, "labels") {
        lines.extend_from_slice(labels.notes());
    }
    lines
}

pub fn lines(side: &MapSide) -> Option<Vec<String>> {
    cached_lines(side, &mut Default::default())
}

const FACT_READS: [(TableId, &[&str]); 7] = [
    (TableId::NavalBases, &["countries_unreadable"]),
    (TableId::DivisionTemplateIcons, &["model_unreadable"]),
    (TableId::ShipModels, &["counter"]),
    (TableId::WeatherRegions, &["light_rain", "heavy_rain", "snow", "blizzard", "sandstorm"]),
    (TableId::WeatherProvinces, &["display"]),
    (TableId::Divisions, &[]),
    (TableId::TaskForces, &[]),
];

type Fed = Vec<Option<(bool, Option<replay_data::Hour>, bool)>>;

fn fed(side: &MapSide) -> Fed {
    let mirrors = side.parts().map(|(mirrors, _)| mirrors);
    FACT_READS
        .iter()
        .map(|&(table, fields)| {
            let mirror = mirrors?.get(table)?;
            let held = fields.iter().all(|&field| column(table, field).is_some_and(|at| mirror.holds(at)));
            Some((mirror.complete(), mirror.head(), held))
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct FactsCache {
    at: Option<(replay_data::Hour, u64, Fed)>,
    findings: (RowFacts, Vec<String>),
}

pub(crate) fn cached_lines(side: &MapSide, cache: &mut FactsCache) -> Option<Vec<String>> {
    let hour = side.applied()?;
    let head = Head { side, hour };
    let at = (hour, side.clock().epoch(), fed(side));
    if cache.at.as_ref() != Some(&at) {
        cache.findings = facts(side);
        cache.at = Some(at);
    }
    let raids = raid_notes(side);
    let mut lines = made(side, &head, raids.as_deref().map_or(&[], Vec::as_slice), &cache.findings);
    lines.extend(side.refusals().map(|(name, why)| format!("Layer {name} is refused: {why}")));
    Some(lines)
}
