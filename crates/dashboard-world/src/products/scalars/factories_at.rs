use super::factory_mix::group_count;
use super::{Named, branch, rows};
use dashboard_base::datasets::Dataset;
use dashboard_base::{Source, products::{LoadContext, at_hour::{At, AtHour, Read, field_columns}}};
use dataset::catalogue::{FACTORIES, FACTORY_GROUPS};
use dataset::rows::{CountryRows, count};
use dataset::{Identities, Params, State};
use replay_data::rows::{TableId, tables};
use replay_frame::frame::DecodedFrame;
use serde::{Deserialize, Serialize};
use std::io;

pub struct FactoriesAt;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FactoriesAtParams {
    pub branch_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactoryCounts {
    pub tag: String,
    pub slot: u32,
    pub groups: [[Option<i64>; 4]; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactoriesAtReply {
    pub rows: Vec<FactoryCounts>,
    pub unplaced: u32,
    pub missing: Option<String>,
    pub warnings: Vec<String>,
}

dashboard_base::reply_warnings!(FactoriesAtReply);

const MODES: [&str; 4] = ["built", "free", "topBar", "damaged"];

impl AtHour for FactoriesAt {
    const KEY: &'static str = "factories-at";
    const TITLE: &'static str = "Factories";
    const CONTENT_DEPENDENT: bool = false;
    const INTERACTIVE: bool = false;
    type Params = FactoriesAtParams;
    const FIELDS: dashboard_base::products::Fields = dashboard_base::fields![branchId];
    type Reply = FactoriesAtReply;
    type Context = ();

    fn validate(params: &Self::Params) -> Result<(), &'static str> {
        branch(&params.branch_id)
    }

    fn tables(_params: &Self::Params) -> Vec<TableId> {
        vec![TableId::CountryFactories]
    }

    fn columns(table: TableId) -> Option<Vec<usize>> {
        (table == TableId::CountryFactories).then(|| {
            field_columns(
                table,
                &[
                    "military_total_raw", "military_damaged_raw", "military_to_overlord", "military_to_others",
                    "naval_total_raw", "naval_damaged_raw", "naval_to_overlord", "naval_to_others",
                    "civilian_total_raw", "civilian_damaged_raw", "civilian_to_overlord", "civilian_to_others",
                    "consumer_goods", "contract_payments", "special_projects", "license_imports", "trade_imports",
                ],
            )
        })
    }

    fn reads(_params: &Self::Params, _owner: Option<dashboard_base::products::at_hour::Owner>, step: usize, _held: &DecodedFrame) -> Vec<Read> {
        if step == 0 { vec![Read::all(TableId::CountryFactories)] } else { Vec::new() }
    }

    fn context(_source: &Source, _load: &LoadContext) -> io::Result<Self::Context> {
        Ok(())
    }

    fn reply(frame: &DecodedFrame, _params: &Self::Params, at: &At<'_, Self::Context>) -> io::Result<Self::Reply> {
        let held = match rows::<tables::CountryFactories>(frame) {
            Ok(held) => held,
            Err(reason) => return Ok(FactoriesAtReply { rows: Vec::new(), unplaced: 0, missing: Some(format!("Factories are not known at this hour: {reason}")), warnings: Vec::new() }),
        };
        let named = Named::new(at.holders, frame.hour);
        let mut out = Vec::with_capacity(held.len());
        let mut unplaced = 0;
        for row in held {
            let Some(tag) = named.id(row.country) else {
                unplaced += 1;
                continue;
            };
            let groups = std::array::from_fn(|g| MODES.map(|mode| group_count(row, g, mode)));
            out.push(FactoryCounts { tag: tag.to_owned(), slot: row.country, groups });
        }
        out.sort_unstable_by(|a, b| a.tag.cmp(&b.tag).then(a.slot.cmp(&b.slot)));
        let warnings = if unplaced > 0 { vec![format!("{unplaced} factory rows belong to no country at this hour")] } else { Vec::new() };
        Ok(FactoriesAtReply { rows: out, unplaced, missing: None, warnings })
    }
}

pub struct FactoriesByCountry;

const NOT_WHOLE: &str = "A factory count does not fit a whole number the game shows";

impl Dataset for FactoriesByCountry {
    type Product = FactoriesAt;
    const DESCRIPTOR: &'static dataset::Descriptor = &FACTORIES;

    fn params(branch: u64, _params: &Params) -> FactoriesAtParams {
        FactoriesAtParams { branch_id: branch.to_string() }
    }

    fn state(reply: &FactoriesAtReply, identities: &Identities, hour: i32) -> State {
        let mut rows = CountryRows::new(&FACTORIES, identities, hour);
        if let Some(missing) = &reply.missing {
            return State { table: rows.finish(), missing: Some(missing.as_str().into()) };
        }
        let at = |rows: &CountryRows<'_>, group: &str, mode: &str| rows.at(&format!("{group}.{mode}"));
        let columns: Vec<[usize; 4]> = FACTORY_GROUPS.iter().map(|g| [at(&rows, g, "built"), at(&rows, g, "available"), at(&rows, g, "top-bar"), at(&rows, g, "damaged")]).collect();
        let totals = [at(&rows, "all", "built"), at(&rows, "all", "available"), at(&rows, "all", "top-bar")];
        for row in &reply.rows {
            let cells = rows.row(&row.tag, Some(row.slot));
            for (group, columns) in row.groups.iter().zip(&columns) {
                for (value, &column) in group.iter().zip(columns) {
                    cells[column] = count(*value, Some(NOT_WHOLE), None);
                }
            }
            for (mode, &column) in totals.iter().enumerate() {
                let sum = row.groups.iter().try_fold(0i64, |sum, group| sum.checked_add(group[mode]?));
                cells[column] = count(sum, Some(NOT_WHOLE), None);
            }
        }
        State::new(rows.finish())
    }
}

dashboard_base::dataset!(FactoriesByCountry);
