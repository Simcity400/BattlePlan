use std::cell::RefCell;
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cause {
    CaptureMode,
    OlderFormat,
    FormatChanged,
    Mod { name: String },
    Dlc { name: String },
    GameBuild { version: String },
    Damage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub cause: Option<Cause>,
    pub reason: String,
    pub data: Vec<(String, Option<i32>)>,
}

#[derive(Default)]
pub struct Unheld {
    met: Mutex<Met>,
}

#[derive(Default)]
struct Met {
    by_cause: BTreeMap<Cause, Entry>,
    by_reason: BTreeMap<String, Entry>,
}

struct Entry {
    reason: String,
    data: BTreeMap<String, Option<i32>>,
}

impl Entry {
    fn new(reason: &str) -> Self {
        Self { reason: reason.to_owned(), data: BTreeMap::new() }
    }

    fn met(&mut self, data: &str, hour: Option<i32>) {
        match self.data.get_mut(data) {
            Some(first) => *first = earliest(*first, hour),
            None => {
                self.data.insert(data.to_owned(), hour);
            }
        }
    }
}

fn earliest(held: Option<i32>, hour: Option<i32>) -> Option<i32> {
    match (held, hour) {
        (Some(held), Some(hour)) => Some(held.min(hour)),
        (held, hour) => held.or(hour),
    }
}

impl Unheld {
    pub fn met(&self, data: &str, reason: &str, cause: Option<Cause>, hour: Option<i32>) {
        if reason.is_empty() {
            return;
        }
        let mut met = self.met.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = match cause {
            Some(cause) => met.by_cause.entry(cause).or_insert_with(|| Entry::new(reason)),
            None => {
                if !met.by_reason.contains_key(reason) {
                    met.by_reason.insert(reason.to_owned(), Entry::new(reason));
                }
                met.by_reason.get_mut(reason).expect("inserted above")
            }
        };
        entry.met(data, hour);
    }

    pub fn groups(&self) -> Vec<Group> {
        let met = self.met.lock().unwrap_or_else(PoisonError::into_inner);
        let group = |cause: Option<&Cause>, entry: &Entry| Group {
            cause: cause.cloned(),
            reason: entry.reason.clone(),
            data: entry.data.iter().map(|(data, hour)| (data.clone(), *hour)).collect(),
        };
        met.by_cause.iter().map(|(cause, entry)| group(Some(cause), entry)).chain(met.by_reason.values().map(|entry| group(None, entry))).collect()
    }

    pub fn len(&self) -> usize {
        let met = self.met.lock().unwrap_or_else(PoisonError::into_inner);
        met.by_cause.len() + met.by_reason.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn enter(self: &Arc<Self>) -> Entered {
        let previous = CURRENT.with(|current| current.borrow_mut().replace(Arc::clone(self)));
        Entered { previous, _thread: PhantomData }
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<Unheld>>> = const { RefCell::new(None) };
}

pub fn report(data: &str, reason: &str, cause: Option<Cause>, hour: Option<i32>) {
    CURRENT.with(|current| {
        if let Some(unheld) = current.borrow().as_ref() {
            unheld.met(data, reason, cause, hour);
        }
    });
}

pub fn hush() -> Entered {
    let previous = CURRENT.with(|current| current.borrow_mut().take());
    Entered { previous, _thread: PhantomData }
}

pub struct Entered {
    previous: Option<Arc<Unheld>>,
    _thread: PhantomData<*const ()>,
}

impl Drop for Entered {
    fn drop(&mut self) {
        let previous = self.previous.take();
        CURRENT.with(|current| *current.borrow_mut() = previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_is_kept_once_per_data_with_its_earliest_hour_and_only_while_a_recording_is_entered() {
        report("Men", "not read", None, Some(5));
        let first = Arc::new(Unheld::default());
        let second = Arc::new(Unheld::default());
        {
            let _first = first.enter();
            report("Men", "not read", None, Some(9));
            report("Men", "not read", None, Some(3));
            report("Casualties", "not read", None, None);
            report("Divisions", "", None, Some(1));
            {
                let _second = second.enter();
                report("Ships", "not read", None, Some(2));
            }
            {
                let _hushed = hush();
                report("Tanks", "not read yet", None, Some(6));
            }
            report("Fuel", "the mod is unsupported", Some(Cause::Mod { name: "Overhaul".into() }), Some(7));
            report("Oil", "a different sentence", Some(Cause::Mod { name: "Overhaul".into() }), Some(4));
        }
        report("Steel", "not read", None, Some(1));
        assert_eq!(first.len(), 2);
        assert_eq!(
            first.groups(),
            [
                Group {
                    cause: Some(Cause::Mod { name: "Overhaul".into() }),
                    reason: "the mod is unsupported".into(),
                    data: vec![("Fuel".into(), Some(7)), ("Oil".into(), Some(4))],
                },
                Group { cause: None, reason: "not read".into(), data: vec![("Casualties".into(), None), ("Men".into(), Some(3))] },
            ]
        );
        assert_eq!(second.groups(), [Group { cause: None, reason: "not read".into(), data: vec![("Ships".into(), Some(2))] }]);
    }
}
