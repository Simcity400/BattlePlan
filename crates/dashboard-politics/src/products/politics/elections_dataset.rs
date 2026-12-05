use dashboard_base::datasets::Dataset;
use dataset::rows::{CountryRows, count};
use dataset::{Descriptor, Identities, Params, State};

use super::elections::{NextElections, NextElectionsParams, NextElectionsReply};

pub struct ElectionsByCountry;

const LAST_NEEDS_CACHE: &str = "The last election date is unset or reset; only the next election cache is recorded";
const CACHE_NOT_RECORDED: &str = "The next election cache was not recorded at this hour";
const INTERVAL_NOT_RECORDED: &str = "The election interval was not recorded at this hour";

impl Dataset for ElectionsByCountry {
    type Product = NextElections;

    fn params(branch: u64, _params: &Params) -> NextElectionsParams {
        NextElectionsParams { branch_id: branch.to_string(), countries: None, group: None }
    }

    fn state(descriptor: &'static Descriptor, reply: &NextElectionsReply, identities: &Identities, hour: i32) -> State {
        let mut rows = CountryRows::new(descriptor, identities, hour);
        if !reply.recorded {
            let reason = reply.warnings.first().map_or("Politics not recorded at this hour", String::as_str);
            return State::with_missing(rows.finish(), format!("Politics are not known at this hour: {reason}"));
        }
        if let Some(refused) = &reply.refused {
            return State::with_missing(rows.finish(), refused.as_str());
        }
        let last_col = rows.at("last");
        let next_col = rows.at("next");
        let interval_col = rows.at("interval");
        for entry in &reply.rows {
            let slot = entry.key.parse::<u32>().ok();
            let cells = rows.row(&entry.tag, slot);
            cells[last_col] = count(entry.last.map(i64::from), Some(LAST_NEEDS_CACHE), None);
            let next_missing = if entry.last.is_none() { CACHE_NOT_RECORDED } else { INTERVAL_NOT_RECORDED };
            cells[next_col] = count(entry.next.map(i64::from), Some(next_missing), None);
            cells[interval_col] = count(entry.interval.map(i64::from), Some(INTERVAL_NOT_RECORDED), None);
        }
        State::new(rows.finish())
    }
}
