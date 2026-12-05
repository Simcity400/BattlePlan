mod support;

use proptest::prelude::*;
use std::{fs, sync::OnceLock};
use support::{Keyed, Profile, Rng, Scratch, Table, bake_coarse, bake_fine, key, table_states};
use timeline::{Cursor, Span, Writer};

const EPOCH: i32 = 43_800_000;

struct Valid {
    bytes: Vec<u8>,
    states: Vec<Table>,
    span: Span,
}

fn valid() -> &'static Valid {
    static VALID: OnceLock<Valid> = OnceLock::new();
    VALID.get_or_init(|| {
        let scratch = Scratch::new("fuzz-source");
        let path = scratch.file("t.bptl");
        let hours = 24 * 40 + 7;
        let span = Span::new(EPOCH + 5, EPOCH + 4 + hours as i32).expect("span");
        let profile = Profile { rows: 30, columns: 3, change_per_mille: 700, rows_per_change: 30, churn_per_mille: 100 };
        let states = table_states(17, profile, hours);
        let mut writer = Writer::create(&path, &key("fuzz"), span, Keyed::default(), &states[0]).expect("create");
        let mut rng = Rng(4);
        bake_coarse(&mut writer, &states, span.day_count(), &mut rng, 100);
        bake_fine(&mut writer, &states, span.last() - 30, &mut rng, 100);
        writer.close().expect("close");
        Valid { bytes: fs::read(&path).expect("read"), states, span }
    })
}

#[derive(Clone, Debug)]
enum Damage {
    Flip { at: u64, mask: u8 },
    Fill { at: u64, len: u16, byte: u8 },
    Cut { at: u64 },
}

fn damage() -> impl Strategy<Value = Damage> {
    prop_oneof![
        4 => (any::<u64>(), 1u8..=255).prop_map(|(at, mask)| Damage::Flip { at, mask }),
        2 => (any::<u64>(), 1u16..512, any::<u8>()).prop_map(|(at, len, byte)| Damage::Fill { at, len, byte }),
        1 => any::<u64>().prop_map(|at| Damage::Cut { at }),
    ]
}

fn apply(bytes: &mut Vec<u8>, damage: &Damage) {
    let len = bytes.len() as u64;
    match *damage {
        Damage::Flip { at, mask } => bytes[(at % len) as usize] ^= mask,
        Damage::Fill { at, len: count, byte } => {
            let start = (at % len) as usize;
            let end = (start + usize::from(count)).min(bytes.len());
            bytes[start..end].fill(byte);
        }
        Damage::Cut { at } => bytes.truncate((at % len) as usize),
    }
}

fn read_everything(path: &std::path::Path, valid: &Valid, rng: &mut Rng) -> Result<(), TestCaseError> {
    let Ok(mut cursor) = Cursor::open(path, &key("fuzz"), valid.span, Keyed::default()) else {
        return Ok(());
    };
    let span = valid.span;
    let mut hours: Vec<i32> = (span.first()..=span.last()).collect();
    for _ in 0..200 {
        hours.push(span.first() + rng.below(span.last() as u64 - span.first() as u64 + 1) as i32);
    }
    for hour in hours {
        if let Ok(position) = cursor.seek(hour) {
            prop_assert_eq!(cursor.state(), Some(&valid.states[(position.shows - span.first()) as usize]), "hour {}", hour);
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(160))]

    #[test]
    fn damaged_files_never_panic_and_never_read_wrong_states(
        damages in proptest::collection::vec(damage(), 1..6),
        seed in any::<u64>(),
    ) {
        let valid = valid();
        let scratch = Scratch::new("fuzz");
        let mut bytes = valid.bytes.clone();
        for damage in &damages {
            if !bytes.is_empty() {
                apply(&mut bytes, damage);
            }
        }
        let path = scratch.file("t.bptl");
        fs::write(&path, &bytes).expect("write");
        read_everything(&path, valid, &mut Rng(seed))?;
        if let Ok(mut writer) = Writer::resume(&path, &key("fuzz"), Keyed::default()) {
            let frontier = writer.frontier();
            prop_assert!(frontier.fine_through <= valid.span.last());
            if let Some(hour) = writer.next_hour() {
                writer.append_hour(hour, Some(&valid.states[(hour - valid.span.first()) as usize])).expect("append");
            }
            writer.close().expect("close");
            read_everything(&path, valid, &mut Rng(seed ^ 1))?;
        }
    }

    #[test]
    fn random_bytes_are_refused_without_panicking(
        bytes in proptest::collection::vec(any::<u8>(), 0..6000),
        magic in any::<bool>(),
    ) {
        let scratch = Scratch::new("noise");
        let path = scratch.file("t.bptl");
        let mut bytes = bytes;
        if magic && bytes.len() >= 8 {
            bytes[..8].copy_from_slice(b"BPTLINE\x01");
        }
        fs::write(&path, &bytes).expect("write");
        prop_assert!(Cursor::open(&path, &key("fuzz"), Span::new(EPOCH, EPOCH + 10).expect("span"), Keyed::default()).is_err());
        prop_assert!(Writer::resume(&path, &key("fuzz"), Keyed::default()).is_err());
    }
}
