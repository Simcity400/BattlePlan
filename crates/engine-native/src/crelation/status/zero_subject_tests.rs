use super::*;
use engine_native_memory::memory::SliceMemory;

const STATUS: usize = 0x100;
const SUBJECT: usize = 0x600;

fn fixture(kind: u32, parties: [u32; 2]) -> Vec<u8> {
    let mut bytes = vec![0; 0x800];
    bytes[STATUS + SUBJECT_RELATION..STATUS + SUBJECT_RELATION + 8]
        .copy_from_slice(&(SUBJECT as u64).to_le_bytes());
    bytes[SUBJECT..SUBJECT + 8]
        .copy_from_slice(&(csubject_relation::VTABLE_RVA.0 as u64).to_le_bytes());
    bytes[SUBJECT + crelation::TYPE_ID..SUBJECT + crelation::TYPE_ID + 4]
        .copy_from_slice(&kind.to_le_bytes());
    for (index, party) in parties.into_iter().enumerate() {
        let at = SUBJECT + crelation::FIRST_COUNTRY + index * 4;
        bytes[at..at + 4].copy_from_slice(&party.to_le_bytes());
    }
    bytes
}



#[test]
fn subject_parties_preserve_zero_alias_and_extreme_raw_references() {
    for parties in [[0, u32::MAX], [7, 0], [7, 71]] {
        let bytes = fixture(engine_sites::FixedToken::SubjectRelation.id(), parties);
        let memory = SliceMemory {
            base: 0,
            bytes: &bytes,
        };
        assert_eq!(
            zero_subject_at(&memory, 0, STATUS, &mut ForwardZeroObservation::default()),
            Ok(ZeroSubjectInputs {
                relation_type: Some(engine_sites::FixedToken::SubjectRelation.id()),
                parties: Some(if parties[0] == 0 {
                    [Some(0), None]
                } else {
                    parties.map(Some)
                }),
            })
        );
    }
}
