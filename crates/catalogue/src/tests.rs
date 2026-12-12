use std::collections::BTreeSet;
use std::path::Path;

use views::{Family, Program, Stamped, View};

use crate::{BATCHES, dataset, datasets, view, views};

#[test]
fn every_dataset_and_view_is_registered_once_and_every_view_reads_the_registered_descriptor() {
    let names: Vec<&str> = datasets().map(|d| d.descriptor().name).collect();
    let unique: BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(unique.len(), names.len(), "a dataset is registered twice: {names:?}");
    let ids: Vec<String> = views().map(|v| v.id()).collect();
    let distinct: BTreeSet<&String> = ids.iter().collect();
    assert_eq!(distinct.len(), ids.len(), "a view is registered twice: {ids:?}");
    for v in views() {
        assert!(std::ptr::eq(view(v.kind, v.view).expect("a listed view is found by name"), v), "{}", v.id());
        assert_eq!(hosted(v), Ok(()), "every listed view is hosted on its first read and the tables beside it");
        for read in v.reads {
            let registered = dataset(read.dataset.name).unwrap_or_else(|| panic!("{} reads {}, which no batch registers", v.id(), read.dataset.name));
            assert!(std::ptr::eq(registered.descriptor(), read.dataset), "{} reads a descriptor named {} that is not the registered one", v.id(), read.dataset.name);
        }
    }
}

static UNLISTED: View = View {
    kind: "unlisted",
    view: "default",
    title: "Unlisted",
    group: "Test",
    label: "Unlisted",
    family: Family::Table,
    reads: &[],
    options: &[],
    program: Program::Table(|_, _, _, _, _| Err(views::not_built("an unlisted view draws nothing"))),
    choose: None,
};

fn hosted(v: &View) -> Result<(), String> {
    if v.reads.is_empty() {
        return Err(format!("{} declares no read", v.id()));
    }
    v.hosted().map_err(|e| e.to_string())
}

static TWO: View = View {
    kind: "unlisted",
    view: "two",
    title: "Two reads",
    group: "Test",
    label: "Two reads",
    family: Family::Table,
    reads: &[views::Read { dataset: &dataset::catalogue::ARMY, params: &[] }, views::Read { dataset: &dataset::catalogue::FACTORIES, params: &[] }],
    options: &[],
    program: Program::Table(|_, _, _, _, _| Err(views::not_built("a view of two reads draws nothing"))),
    choose: None,
};

static BESIDE_A_SERIES: View = View { view: "beside-series", reads: &[views::Read { dataset: &dataset::catalogue::ARMY, params: &[] }, views::Read { dataset: &native_world::score::SCORE, params: &[] }], ..TWO };

#[test]
fn a_view_with_two_declared_reads_cannot_silently_run_on_only_the_first() {
    assert_eq!(hosted(&TWO), Ok(()), "a table beside the first read is hosted at the playhead and handed to the projection");
    assert_eq!(hosted(&BESIDE_A_SERIES), Err(views::ViewError::Beside { view: "unlisted/beside-series".to_owned(), dataset: "world.score" }.to_string()), "a read that cannot be hosted beside the first is refused by name, not dropped");
}

fn drawn(program: &Program) -> Family {
    match program {
        Program::Bars(_) | Program::BarsAt(_) => Family::Bars,
        Program::Table(_) | Program::Log(_) | Program::HistoryTable(_) => Family::Table,
        Program::Meter(_) => Family::Meter,
        Program::Breakdown(_) => Family::Breakdown,
        Program::Card(_) => Family::Card,
        Program::Flow(_) => Family::Flow,
        Program::HeatMatrix(_) => Family::HeatMatrix,
        Program::Upgrades(_) => Family::Upgrades,
        Program::TimeChart(_) => Family::TimeChart,
        Program::Timeline(_) => Family::Timeline,
        Program::HeatLanes(_) => Family::HeatLanes,
        Program::Stamped(Stamped::Bars(_)) => Family::Bars,
        Program::Stamped(Stamped::Table(_)) => Family::Table,
        Program::Stamped(Stamped::Meter(_)) => Family::Meter,
        Program::Stamped(Stamped::Breakdown(_)) => Family::Breakdown,
        Program::Stamped(Stamped::Card(_)) => Family::Card,
        Program::Stamped(Stamped::Flow(_)) => Family::Flow,
        Program::Stamped(Stamped::HeatMatrix(_)) => Family::HeatMatrix,
        Program::Stamped(Stamped::Upgrades(_)) => Family::Upgrades,
        Program::Stamped(Stamped::Log(_)) => Family::Table,
    }
}

#[test]
fn every_registered_views_family_is_the_family_its_program_draws() {
    for v in views() {
        assert_eq!(v.family, drawn(&v.program), "{} declares one family and draws another", v.id());
    }
    assert!(views().count() > 0);
}

#[test]
fn a_view_no_batch_lists_is_not_found_by_name() {
    assert!(view(UNLISTED.kind, UNLISTED.view).is_none(), "nothing registers a view but its batch's line");
    assert!(views().all(|v| !std::ptr::eq(v, &raw const UNLISTED)));
}

fn leaves(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(root)
        .expect("the crates folder")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("native-") && root.join(name).join("Cargo.toml").is_file())
        .collect();
    out.sort();
    out
}

#[test]
fn every_leaf_crate_in_the_tree_has_its_line_in_the_list() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source = std::fs::read_to_string(here.join("src").join("lib.rs")).expect("the catalogue's source");
    let manifest = std::fs::read_to_string(here.join("Cargo.toml")).expect("the catalogue's manifest");
    let list = &source[source.find("pub static BATCHES").expect("the list")..];
    let list = &list[..list.find("];").expect("the list's end")];
    for leaf in leaves(here.parent().expect("the crates folder")) {
        let path = leaf.replace('-', "_");
        assert!(manifest.contains(&format!("{leaf}.workspace = true")), "{leaf} is in the tree but the catalogue does not depend on it");
        assert!(list.contains(&format!("{path}::VIEWS")) && list.contains(&format!("{path}::")), "{leaf} is in the tree but has no line in BATCHES");
    }
    assert!(!BATCHES.is_empty());
}

#[test]
fn with_a_country_followed_only_the_views_that_must_ask_open_on_a_choice() {
    let followed = |v: &'static View| {
        let given = v.options.iter().any(|spec| spec.name == views::common::COUNTRY.name).then(|| (views::common::COUNTRY.name.to_owned(), views::OptionValue::Country(Some("KQA".into()))));
        v.options(given).expect("a followed country is a valid option")
    };
    let asking: Vec<String> = views().filter(|v| v.unbound(&followed(v)).is_some()).map(View::id).collect();
    assert_eq!(asking, Vec::<String>::new());
}
