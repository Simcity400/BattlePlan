//! The files of the pictures that have a number, for whoever writes sprites down.
use std::{collections::BTreeMap, sync::Mutex};

static GIVEN: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());
static LATE: Mutex<BTreeMap<usize, String>> = Mutex::new(BTreeMap::new());

pub fn give(images: &[super::GuiSource]) {
    *GIVEN.lock().unwrap() = images.iter().map(|own| own.path().map(|path| String::from_utf8_lossy(path).into_owned())).collect();
}
pub fn late(id: usize, name: String) { LATE.lock().unwrap().insert(id, name); }
pub fn name(id: usize) -> Option<String> { GIVEN.lock().unwrap().get(id).cloned().flatten().or_else(|| LATE.lock().unwrap().get(&id).cloned()) }
