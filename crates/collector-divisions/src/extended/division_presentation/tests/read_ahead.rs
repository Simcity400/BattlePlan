use super::*;
use std::cell::Cell;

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
            base: 0x1000,
            bytes: self.bytes,
        }
        .copy(at, out)
    }
}
struct Reads<'a> {
    source: Source<'a>,
    serial: bool,
    members: Cell<usize>,
}
impl Memory for Reads<'_> {
    fn copy(&self, at: usize, out: &mut [u8]) -> bool {
        if out.len() == cname_group_member::INPUT_SPAN {
            self.members.set(self.members.get() + 1);
        }
        self.source.copy(at, out)
    }
    fn copy_records(
        &self,
        sources: engine_native_memory::memory::RecordSources<'_>,
        layout: &engine_native_memory::memory::RecordLayout<'_>,
        out: &mut [u8],
    ) -> usize {
        if layout.stride() == cname_group_member::INPUT_SPAN {
            if self.serial {
                return 0;
            }
            self.members.set(self.members.get() + 1);
        }
        self.source.copy_records(sources, layout, out)
    }
}
fn fixture(count: usize) -> (Vec<u8>, Vec<DivisionSeed>) {
    let mut bytes = Vec::new();
    let seeds = (0..count)
        .map(|index| {
            let pointer = 0x1000 + bytes.len();
            let mut span = member(0, b"NAME", index as i32 - 4);
            let cache = cname_group_member::CACHED_NAME;
            let text = 0x1000 + count * cname_group_member::INPUT_SPAN + index * 32;
            span[cache..cache + 8].copy_from_slice(&(text as u64).to_le_bytes());
            span[cache + 16..cache + 24].copy_from_slice(&20_u64.to_le_bytes());
            span[cache + 24..cache + 32].copy_from_slice(&20_u64.to_le_bytes());
            bytes.extend_from_slice(&span);
            DivisionSeed {
                division: ((index as u64 + 1) << 32) | 9,
                country_ordinal: Some(index as u32),
                name_member: Some(pointer),
                ..Default::default()
            }
        })
        .collect();
    for index in 0..count {
        bytes.extend_from_slice(&[b'A' + (index % 26) as u8; 20]);
        bytes.extend_from_slice(&[0; 12]);
    }
    (bytes, seeds)
}
fn reads(bytes: &[u8], serial: bool, fault: Option<usize>, once: bool) -> Reads<'_> {
    Reads {
        source: Source {
            bytes,
            fault,
            once,
            spent: Cell::new(false),
        },
        serial,
        members: Cell::new(0),
    }
}
fn capture(memory: &impl Memory, seeds: &[DivisionSeed]) -> Captured {
    let mut captured = Captured::with_capacities(&Capacities {
        status: seeds.len(),
        name_bytes: seeds.len() * 20,
        cached_name_bytes: seeds.len() * 20,
        ..Capacities::default()
    });
    captured.capture_naming(memory, 0, seeds);
    captured
}
fn same(actual: &Captured, serial: &Captured) {
    assert_eq!(actual.naming.len, serial.naming.len);
    assert_eq!(actual.naming.required, serial.naming.required);
    for (row, old) in actual.naming.first.iter().zip(&serial.naming.first) {
        assert_eq!(row.division, old.division);
        assert_eq!(row.country_ordinal, old.country_ordinal);
        assert_eq!(row.inputs, old.inputs);
        assert_eq!(row.failure, old.failure);
        assert_eq!(row.cached_name, old.cached_name);
        assert_eq!(row.cached_failure, old.cached_failure);
    }
    assert_eq!(
        &actual.names.first[..actual.names.len],
        &serial.names.first[..serial.names.len]
    );
    assert_eq!(
        &actual.cached_names.first[..actual.cached_names.len],
        &serial.cached_names.first[..serial.cached_names.len]
    );
    assert_eq!(actual.names.required, serial.names.required);
    assert_eq!(actual.cached_names.required, serial.cached_names.required);
}

#[test]
fn batched_naming_absent_null_and_duplicate_members_equal_serial() {
    let (bytes, mut seeds) = fixture(65);
    seeds[0].name_member = None;
    seeds[1].name_member = Some(0);
    seeds[63].name_member = seeds[2].name_member;
    seeds[64].name_member = seeds[2].name_member;
    let batch = reads(&bytes, false, None, false);
    let actual = capture(&batch, &seeds);
    same(&actual, &capture(&reads(&bytes, true, None, false), &seeds));
    assert_eq!(
        batch.members.get(),
        2,
        "duplicate members still share each gather"
    );
    assert!(actual.naming.first[0].inputs.is_none());
    assert!(actual.naming.first[1].inputs.is_none());
    let duplicate = |index: usize| {
        let inputs = actual.naming.first[index].inputs.unwrap();
        let (start, len) = inputs.custom;
        (inputs.order, &actual.names.first[start..start + len])
    };
    assert_eq!(duplicate(63), duplicate(64));
}
