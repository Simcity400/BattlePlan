use super::*;
use std::cell::Cell;

const SLOTS: usize = 0x1000;
const OBJECTS: usize = 0x20000;
struct Source<'a> {
    bytes: &'a [u8],
    fault: Option<usize>,
    once: bool,
    spent: Cell<bool>,
}
impl Memory for Source<'_> {
    fn copy(&self, at: usize, out: &mut [u8]) -> bool {
        if self
            .fault
            .is_some_and(|fault| at <= fault && fault - at < out.len())
            && (!self.once || !self.spent.replace(true))
        {
            out.fill(0xff);
            return false;
        }
        engine_native_memory::memory::SliceMemory {
            base: 0,
            bytes: self.bytes,
        }
        .copy(at, out)
    }
}
struct Reads<'a> {
    source: Source<'a>,
    requests: Cell<usize>,
}
impl Memory for Reads<'_> {
    fn copy(&self, at: usize, out: &mut [u8]) -> bool {
        self.requests.set(self.requests.get() + 1);
        self.source.copy(at, out)
    }
    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        out: &mut [u8],
    ) -> usize {
        self.requests.set(self.requests.get() + 1);
        self.source.copy_records(sources, layout, out)
    }
}
fn world(countries: usize) -> (Vec<u8>, Vec<carmy::DivisionSeed>) {
    let mut bytes = vec![0; OBJECTS + countries * 0x100];
    let seeds = (0..countries)
        .map(|index| {
            let pointer = OBJECTS + index * 0x100;
            bytes[pointer..pointer + 8]
                .copy_from_slice(&(cprovince::VTABLE_RVA.0 as u64).to_le_bytes());
            let at = pointer + cprovince::ID;
            bytes[at..at + 4].copy_from_slice(&(index as u32 + 1).to_le_bytes());
            let at = SLOTS + (index + 1) * 8;
            bytes[at..at + 8].copy_from_slice(&(pointer as u64).to_le_bytes());
            carmy::DivisionSeed {
                division: ((index as u64 + 1) << 32) | 9,
                roster_owner: Some(index as u32 + 1),
                location: Some(pointer),
                ..Default::default()
            }
        })
        .collect();
    (bytes, seeds)
}
#[derive(Debug, PartialEq)]
struct Snapshot {
    ids: Vec<u32>,
    failure: Option<&'static str>,
    memo: Vec<(usize, u64)>,
}
fn capture(
    bytes: &[u8],
    seeds: &[carmy::DivisionSeed],
    batched: bool,
    fault: Option<usize>,
    once: bool,
) -> (Snapshot, usize) {
    let memory = Reads {
        source: Source {
            bytes,
            fault,
            once,
            spent: Cell::new(false),
        },
        requests: Cell::new(0),
    };
    let mut identities = CoreIdentities::new(
        0,
        Array {
            data: SLOTS,
            count: seeds
                .iter()
                .map(|seed| (seed.division >> 32) as u32)
                .max()
                .unwrap_or(0)
                + 1,
        },
    );
    let mut ids = Vec::new();
    let mut failure = None;
    'walk: for chunk in seeds.chunks(64) {
        if batched {
            identities.stage_provinces(&memory, chunk);
        }
        for seed in chunk {
            match identities.province(&memory, seed.location.unwrap_or(0)) {
                Ok(id) => ids.push(id),
                Err(reason) => {
                    failure = Some(reason);
                    break 'walk;
                }
            }
        }
    }
    (
        Snapshot {
            ids,
            failure,
            memo: identities
                .locations
                .iter()
                .map(|entry| (entry.pointer, entry.value))
                .collect(),
        },
        memory.requests.get(),
    )
}


#[test]
fn batched_core_province_collision_revisit_duplicates_and_null_equal_serial() {
    let (bytes, all) = world(512);
    let first = all[0];
    let collision = *all
        .iter()
        .skip(1)
        .find(|seed| {
            CoreIdentities::slot(seed.location.unwrap())
                == CoreIdentities::slot(first.location.unwrap())
        })
        .unwrap();
    let seeds = [
        first,
        collision,
        first,
        first,
        carmy::DivisionSeed::default(),
    ];
    let actual = capture(&bytes, &seeds, true, None, false);
    let serial = capture(&bytes, &seeds, false, None, false);
    assert_eq!(actual.0, serial.0);
    assert_eq!(actual.0.ids.last(), Some(&0));
    assert_eq!(
        (actual.1, serial.1),
        (2, 6),
        "a colliding revisit still uses its staged identity"
    );
    for fault in [
        collision.location.unwrap(),
        collision.location.unwrap() + cprovince::ID,
        SLOTS + (collision.division >> 32) as usize * 8,
    ] {
        assert_eq!(
            capture(&bytes, &seeds, true, Some(fault), false).0,
            capture(&bytes, &seeds, false, Some(fault), false).0
        );
        let actual = capture(&bytes, &seeds, true, Some(fault), true).0;
        let serial = capture(&bytes, &seeds, false, Some(fault), true).0;
        assert!(actual.ids.len() >= serial.ids.len());
        assert_eq!(actual, capture(&bytes, &seeds, false, None, false).0);
    }
}
