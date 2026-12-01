use std::io;

use dashboard_base::datasets::{Context, Dataset as OldDataset, Evaluate, open};
use dashboard_base::products::at_hour::AtHour;
use dataset::{Instance, Params};

pub struct Oracle {
    pub name: &'static str,
    pub open: fn(&Context, &Params) -> Result<Box<dyn Evaluate>, String>,
}

const fn entry<D: OldDataset + 'static>(name: &'static str) -> Oracle
where
    <D::Product as AtHour>::Params: Sync,
    <D::Product as AtHour>::Context: Sync,
{
    Oracle { name, open: open::<D> }
}

pub const ORACLES: &[Oracle] = &[
    entry::<dashboard_world::products::scalars::FactoriesByCountry>("world.factories"),
    entry::<dashboard_land::products::army::ArmyByCountry>("land.army"),
];

pub fn lookup(name: &str) -> io::Result<&'static Oracle> {
    ORACLES.iter().find(|entry| entry.name == name).ok_or_else(|| io::Error::other(format!("no old product answers {name}")))
}

pub fn evaluate(context: &Context, instance: &Instance) -> io::Result<Box<dyn Evaluate>> {
    let oracle = lookup(instance.name())?;
    (oracle.open)(context, &instance.params).map_err(io::Error::other)
}

pub fn instances() -> io::Result<Vec<Instance>> {
    let mut out = Vec::new();
    for oracle in ORACLES {
        let registration = catalogue::dataset(oracle.name).ok_or_else(|| io::Error::other(format!("oracle {} is not a catalogued dataset", oracle.name)))?;
        out.extend(crate::instances_of(registration.descriptor()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{ORACLES, instances, lookup};

    #[test]
    fn every_listed_oracle_names_a_distinct_catalogued_dataset_and_enumerates_its_instances() {
        let names: Vec<&str> = ORACLES.iter().map(|entry| entry.name).collect();
        let distinct: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(distinct.len(), names.len(), "an oracle is listed twice: {names:?}");
        for &name in &names {
            assert!(catalogue::dataset(name).is_some(), "oracle {name} is not in the catalogue");
        }
        let expanded: Vec<String> = instances().unwrap().into_iter().map(|instance| instance.to_string()).collect();
        assert!(expanded.contains(&"world.factories".to_owned()), "missing world.factories in {expanded:?}");
        assert!(expanded.contains(&"land.army?count=owner".to_owned()), "missing land.army?count=owner in {expanded:?}");
        assert!(expanded.contains(&"land.army?count=host".to_owned()), "missing land.army?count=host in {expanded:?}");
    }

    #[test]
    fn unknown_dataset_oracle_is_refused_by_name() {
        assert_eq!(lookup("world.factories").unwrap().name, "world.factories");
        assert_eq!(lookup("land.army").unwrap().name, "land.army");
        let why = lookup("no.such.dataset").err().expect("unknown dataset is refused").to_string();
        assert_eq!(why, "no old product answers no.such.dataset");
    }
}
