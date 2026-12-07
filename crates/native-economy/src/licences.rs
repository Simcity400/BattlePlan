use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, Hour, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use views::pairs::{FROM, TO};
use widget_data::Format;
use widget_data::model::{Column, RowKey};

use crate::lend_lease_balance::slot_of;

pub const COL_LICENCES: &str = "licences";
pub const UNREAD: &str = "Licences between these countries were not read at this hour";

pub static LICENCES: Descriptor = Descriptor {
    name: "economy.licences",
    version: 1,
    title: "Production licences between countries",
    shape: Shape::Table,
    key: "from>to: the licensing country's canonical slot and the licensee's, one row for every distinct pair with a production licence at the hour",
    columns: &[
        ColumnSpec::new(FROM, CellKind::Value, "The licensing country's canonical slot through CountryLinks, matching the #slot suffix in world.countries").label("Licensed From"),
        ColumnSpec::new(TO, CellKind::Value, "The licensee's canonical slot through CountryLinks, matching the #slot suffix in world.countries").label("Licensed To"),
        ColumnSpec::new(COL_LICENCES, CellKind::Value, "Production licences the licensee holds from the licensing country").label("Licences").unit("Licences"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while CountryLinks or ProductionLicenseRecords is not complete; a licence naming a country with no identity is left out and counted in the population refusal; a country licensing itself is left out",
};

const INPUTS: [Input; 2] = [Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true }, Input { table: TableId::ProductionLicenseRecords, columns: &["giver"], keyed: false }];

pub static DATASET: Dataset = Dataset {
    descriptor: &LICENCES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, _| Box::new(Licences::new()),
};

fn pair_key(from: u32, to: u32) -> u64 {
    (u64::from(from) << 32) | u64::from(to)
}

pub struct Licences {
    shown: Shown<u64>,
    link: usize,
    giver: usize,
    refused: Option<String>,
}

impl Default for Licences {
    fn default() -> Self {
        Self::new()
    }
}

impl Licences {
    pub fn new() -> Self {
        let columns = vec![Column::new(FROM, "Licensed From").format(Format::Integer), Column::new(TO, "Licensed To").format(Format::Integer), Column::new(COL_LICENCES, "Licences").format(Format::Integer)];
        Self { shown: Shown::new(columns), link: fold::column(TableId::CountryLinks, "canonical_slot"), giver: fold::column(TableId::ProductionLicenseRecords, "giver"), refused: None }
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }
}

impl Fold for Licences {
    fn hour(&mut self, at: &Hour<'_>) {
        let (links, records) = (at.input(0), at.input(1));
        let why = (!records.complete())
            .then(|| format!("Licences are not recorded at this hour: {}", records.refusal(TableId::ProductionLicenseRecords)))
            .or_else(|| (!links.complete()).then(|| format!("Which country each licence names is not known at this hour: {}", links.refusal(TableId::CountryLinks))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let quiet = [&links, &records].iter().all(|input| input.quiet() && !input.whole && !input.moved);
        if quiet && self.refused.is_none() {
            return;
        }
        self.refused = None;
        self.shown.refuse(None);
        let mut pairs: BTreeMap<u64, i64> = BTreeMap::new();
        let mut unlinked = 0_u32;
        for (row, key) in records.rows() {
            let giver = records.number(self.giver, row).and_then(|raw| u32::try_from(raw).ok()).and_then(|raw| slot_of(&links, self.link, raw));
            let owner = slot_of(&links, self.link, (key >> 32) as u32);
            match (giver, owner) {
                (Some(from), Some(to)) if from == to => {}
                (Some(from), Some(to)) => *pairs.entry(pair_key(from, to)).or_default() += 1,
                _ => unlinked += 1,
            }
        }
        let gone: Vec<u64> = self.shown.ids().filter(|key| !pairs.contains_key(key)).collect();
        for key in gone {
            self.shown.remove(key);
        }
        for (&key, &licences) in &pairs {
            let (from, to) = (key >> 32, key & u64::from(u32::MAX));
            let cells = vec![count(i64::try_from(from).ok(), None, None), count(i64::try_from(to).ok(), None, None), count(Some(licences), None, None)];
            self.shown.set(key, RowKey::new(format!("{from}>{to}")), cells);
        }
        let refused = (unlinked > 0).then(|| reason(&format!("{unlinked} licences name a country the recording cannot link at this hour; they are left out")));
        self.shown.populate(Population { refused, unplaced: unlinked, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
