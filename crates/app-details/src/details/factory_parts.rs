use app_state::details::Fit;
use dataset::catalogue::FACTORY_GROUPS;
use replay_data::rows::{CountryFactoriesRow, TableId, tables};
use widget_data::model::{Cell, RowKey};
use widget_data::tooltip::{TipRow, TipValue, Tooltip};

use super::Spec;
use super::projects::missing;
use super::reading::{Handle, Missing};

pub const DETAIL: &str = views::factories::DETAIL;
pub const SPEC: Spec = Spec { endpoint: DETAIL, size: (380.0, 560.0), fit: Fit::Anchored, pauses: false, facts: false };
pub const TITLE: &str = "Factories";

pub const NO_ROW: &str = "the recording holds no factory counts for this country at this hour";
pub const NOT_WHOLE: &str = "a factory count does not fit a whole number the game shows";
pub const SEVERAL: &str = "more than one recorded country holds this tag at this hour";
pub const BAD_SUBJECT: &str = "the window's subject names no country";

pub const MODES: [(&str, &str); 3] = [("built", "Built"), ("available", "Available"), ("top-bar", "Top Bar")];
pub const CONTROLLED: &str = "In Controlled States";
pub const OWNED: &str = "In Owned States";
pub const DAMAGED: &str = "Damaged";
pub const FROM_SUBJECTS: &str = "From Subjects";
pub const TO_OVERLORD: &str = "To Overlord";
pub const FROM_OTHERS: &str = "From Other Countries";
pub const TO_OTHERS: &str = "To Other Countries";
pub const TRADE_EXPORTS: &str = "Earned by Trade";
pub const LICENCE_EXPORTS: &str = "Earned by Licences";
pub const CONSUMER_GOODS: &str = "Consumer Goods";
pub const CONTRACTS: &str = "Market Contracts";
pub const PROJECTS: &str = "National Projects";
pub const LICENCE_IMPORTS: &str = "Licence Imports";
pub const TRADE_IMPORTS: &str = "Trade Imports";
pub const UNEXPLAINED: &str = "Unexplained";

pub fn tables() -> [TableId; 2] {
    [TableId::CountryFactories, TableId::CountryLinks]
}

fn shown(raw: i64) -> Option<i64> {
    i32::try_from(raw / 100_000).ok().map(i64::from)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupParts {
    pub parts: Vec<(&'static str, i64)>,
    pub unexplained: Option<i64>,
}

pub fn parts(row: &CountryFactoriesRow) -> Option<[GroupParts; 3]> {
    let groups = [
        (row.military_controlled_raw, row.military_owned_raw, row.military_damaged_raw, row.military_unavailable, row.military_from_subjects, row.military_to_overlord, row.military_from_others, row.military_to_others),
        (row.naval_controlled_raw, row.naval_owned_raw, row.naval_damaged_raw, row.naval_unavailable, row.naval_from_subjects, row.naval_to_overlord, row.naval_from_others, row.naval_to_others),
        (row.civilian_controlled_raw, row.civilian_owned_raw, row.civilian_damaged_raw, row.civilian_unavailable, row.civilian_from_subjects, row.civilian_to_overlord, row.civilian_from_others, row.civilian_to_others),
    ];
    let consumers = [(CONSUMER_GOODS, row.consumer_goods), (CONTRACTS, row.contract_payments), (PROJECTS, row.special_projects), (LICENCE_IMPORTS, row.license_imports), (TRADE_IMPORTS, row.trade_imports)];
    let mut out: Vec<GroupParts> = Vec::with_capacity(3);
    for (at, (controlled, owned, damaged, unavailable, from_subjects, to_overlord, from_others, to_others)) in groups.into_iter().enumerate() {
        let civilian = at == 2;
        let mut held = vec![(CONTROLLED, shown(controlled)?), (OWNED, shown(owned)?), (DAMAGED, shown(damaged)?)];
        held.extend([(FROM_SUBJECTS, from_subjects), (TO_OVERLORD, to_overlord), (FROM_OTHERS, from_others), (TO_OTHERS, to_others)].map(|(part, value)| (part, i64::from(value))));
        let consumed: i64 = if civilian { consumers.iter().map(|(_, value)| i64::from(*value)).sum() } else { 0 };
        let withheld = i64::from(to_overlord) + i64::from(to_others) + consumed;
        if civilian {
            held.extend([(TRADE_EXPORTS, row.civilian_trade_exports), (LICENCE_EXPORTS, row.civilian_license_exports)].map(|(part, value)| (part, i64::from(value))));
            held.extend(consumers.map(|(part, value)| (part, i64::from(value))));
        }
        held.retain(|(_, value)| *value != 0);
        let unexplained = (withheld != i64::from(unavailable)).then(|| i64::from(unavailable) - withheld);
        out.push(GroupParts { parts: held, unexplained });
    }
    out.try_into().ok()
}

pub fn read(handle: &Handle, subject: &str, hour: i32) -> Tooltip {
    let Some(slot) = subject.split_once('#').and_then(|(_, slot)| slot.parse::<u32>().ok()) else { return missing(TITLE, hour, BAD_SUBJECT) };
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let state = match handle.read(&[instance], hour).pop() {
        Some(Ok(state)) => state,
        Some(Err(Missing::Gap { first, last })) => {
            let span = format!("{} – {}", widget_data::date::format_date_time(first), widget_data::date::format_date_time(last));
            return Tooltip::new(TITLE, Some(hour), vec![TipRow::new(crate::missing::RECORDING_GAP, TipValue::Text(span))], scene_marks::Rect::new(0.0, 0.0, 0.0, 0.0));
        }
        Some(Err(Missing::Refused(why))) => return missing(TITLE, hour, &why),
        None => return missing(TITLE, hour, NO_ROW),
    };
    let table = &state.table;
    let Some(at) = table.position(&RowKey::from(subject)) else { return missing(TITLE, hour, NO_ROW) };
    let title = match table.column("name").map(|column| table.cell(at, column)) {
        Some(Cell::Text(name)) => name.text().map_or_else(|| TITLE.to_owned(), |name| name.as_str().to_owned()),
        _ => TITLE.to_owned(),
    };
    let asked = tables();
    let row = match handle.rows(&[(hour, &asked)]).pop() {
        Some(Ok(frame)) => {
            let ids: Vec<u32> = frame.complete::<tables::CountryLinks>().map(|links| links.iter().filter(|link| link.canonical_slot == slot).map(|link| link.id).collect()).unwrap_or_default();
            match frame.complete::<tables::CountryFactories>() {
                Ok(rows) => {
                    let held: Vec<&CountryFactoriesRow> = rows.iter().filter(|row| ids.contains(&row.country)).collect();
                    match held.as_slice() {
                        [one] => Ok((*one).clone()),
                        [] => Err(NO_ROW.to_owned()),
                        _ => Err(SEVERAL.to_owned()),
                    }
                }
                Err(why) => Err(why.to_string()),
            }
        }
        Some(Err(Missing::Gap { .. })) | None => Err(NO_ROW.to_owned()),
        Some(Err(Missing::Refused(why))) => Err(why),
    };
    let parts = row.as_ref().map_err(Clone::clone).and_then(|row| parts(row).ok_or_else(|| NOT_WHOLE.to_owned()));
    let mut rows = Vec::new();
    for (group_at, group) in FACTORY_GROUPS.iter().enumerate() {
        let label = table.column(&format!("{group}.built")).map_or(*group, |column| &*table.columns()[column].label);
        rows.push(TipRow::new(label, TipValue::Text(String::new())).strong());
        for (mode, mode_label) in MODES {
            let value = table.column(&format!("{group}.{mode}")).and_then(|column| table.cell(at, column).value().and_then(widget_data::Value::measured)).map(|count| count.trunc());
            rows.push(TipRow { indent: true, ..TipRow::new(mode_label, value.map_or_else(|| TipValue::NotRecorded(dataset::rows::reason(NO_ROW)), |count| TipValue::Figure(count.to_string()))) });
        }
        match &parts {
            Ok(groups) => {
                for (part, value) in &groups[group_at].parts {
                    rows.push(TipRow { indent: true, ..TipRow::new(*part, TipValue::Figure(value.to_string())) });
                }
                if let Some(residual) = groups[group_at].unexplained {
                    rows.push(TipRow { indent: true, ..TipRow::new(UNEXPLAINED, TipValue::Figure(residual.to_string())) });
                }
            }
            Err(why) => rows.push(TipRow { indent: true, ..TipRow::new(CONTROLLED, TipValue::NotRecorded(dataset::rows::reason(why))) }),
        }
    }
    Tooltip::new(title, Some(hour), rows, scene_marks::Rect::new(0.0, 0.0, 0.0, 0.0))
}
