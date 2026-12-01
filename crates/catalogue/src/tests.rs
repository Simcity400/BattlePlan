use std::collections::BTreeSet;
use std::path::Path;

use views::{Family, Program, View};

use crate::{BATCHES, dataset, datasets, view, views};

#[test]
fn every_dataset_and_view_is_registered_once_and_every_view_reads_the_registered_descriptor() {
    let names: Vec<&str> = datasets().map(|d| d.descriptor().name).collect();
    for chain in dataset::datasets() {
        assert!(dataset(chain.descriptor.name).is_some_and(|r| std::ptr::eq(r.descriptor(), chain.descriptor)), "{} is a chain dataset no batch lists", chain.descriptor.name);
    }
    let unique: BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(unique.len(), names.len(), "a dataset is registered twice: {names:?}");
    let ids: Vec<String> = views().map(|v| v.id()).collect();
    let distinct: BTreeSet<&String> = ids.iter().collect();
    assert_eq!(distinct.len(), ids.len(), "a view is registered twice: {ids:?}");
    for v in views() {
        assert!(std::ptr::eq(view(v.kind, v.view).expect("a listed view is found by name"), v), "{}", v.id());
        assert_eq!(hosted(v), Ok(()), "every listed view is hosted on its one dataset");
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
    program: Program::Table(|_, _, _, _| Err("an unlisted view draws nothing".to_owned())),
    choose: None,
};

fn hosted(v: &View) -> Result<(), String> {
    match v.reads {
        [_] => Ok(()),
        reads => Err(format!("{} declares {} reads, and a view is hosted on exactly one", v.id(), reads.len())),
    }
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
    program: Program::Table(|_, _, _, _| Err("a view of two reads draws nothing".to_owned())),
    choose: None,
};

#[test]
fn a_view_with_two_declared_reads_cannot_silently_run_on_only_the_first() {
    assert_eq!(hosted(&TWO), Err("unlisted/two declares 2 reads, and a view is hosted on exactly one".to_owned()));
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
