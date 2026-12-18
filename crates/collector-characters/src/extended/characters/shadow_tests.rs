use super::*;

const LOCAL: [usize; 4] = [0, 1, 2, 4];

fn inputs(
    current: &Captured,
    shadow: &mut CharacterShadow,
    cached: Option<&[Arc<TableRows>; 4]>,
    branch: BranchId,
) -> [TableInput; N] {
    let cached = std::array::from_fn(|index| cached.map(|rows| &rows[index]));
    current.table_inputs(
        Some(&mut CharacterConversion::new(branch, shadow, cached)),
        None,
    )
}

fn shared(input: &[TableInput; N]) -> [Arc<TableRows>; 4] {
    LOCAL.map(|index| match &input[index] {
        TableInput::SharedComplete(rows) => Arc::clone(rows),
        _ => panic!("expected complete shared table at {index}"),
    })
}

fn assert_canonical(current: &Captured, input: &[TableInput; N]) {
    for (expected, actual) in current.tables().iter().zip(input) {
        match actual {
            TableInput::Sampled(actual) => assert_eq!(actual, expected),
            TableInput::SharedComplete(actual) => {
                assert_eq!(&TableView::Complete((**actual).clone()), expected);
            }
            TableInput::ComparedEqual(_)
            | TableInput::ComparedChanges { .. }
            | TableInput::SliceUpdate { .. }
            | TableInput::UniformOptionalI32 { .. } => {
                panic!("character reuse cannot bypass validation")
            }
        }
    }
}

#[test]
fn character_shadow_every_consumed_field_and_byte_change_misses_independently() {
    let _globals = crate::extended::characters::test_globals();
    type Change = (usize, fn(&mut Captured));
    let changes: &[Change] = &[
        (0, |c| c.characters.rows.rows[0].id += 20),
        (0, |c| c.characters.rows.rows[0].country += 1),
        (0, |c| c.characters.rows.rows[0].name_token_id -= 1),
        (0, |c| c.characters.rows.rows[0].roster += 1),
        (0, |c| c.characters.rows.rows[0].ordinal += 1),
        (0, |c| c.characters.rows.rows[0].name_start += 1),
        (0, |c| c.characters.rows.rows[0].name_len -= 1),
        (0, |c| c.characters.rows.rows[0].token_start += 1),
        (0, |c| c.characters.rows.rows[0].token_len -= 1),
        (0, |c| c.characters.bytes.first[0] ^= 1),
        (0, |c| c.characters.bytes.first[2] ^= 1),
        (0, |c| c.characters.bytes.required += 1),
        (1, |c| c.leaders.rows.rows[0].character += 20),
        (1, |c| c.leaders.rows.rows[0].country += 1),
        (1, |c| c.leaders.rows.rows[0].ideology -= 1),
        (2, |c| c.advisors.rows.rows[0].character += 20),
        (2, |c| c.advisors.rows.rows[0].country += 1),
        (2, |c| c.advisors.rows.rows[0].ordinal += 1),
        (2, |c| c.advisors.rows.rows[0].key_start += 1),
        (2, |c| c.advisors.rows.rows[0].key_len -= 1),
        (2, |c| c.advisors.rows.rows[0].idea_start += 1),
        (2, |c| c.advisors.rows.rows[0].idea_len -= 1),
        (2, |c| c.advisors.rows.rows[0].slot_start += 1),
        (2, |c| c.advisors.rows.rows[0].slot_len -= 1),
        (2, |c| c.advisors.bytes.first[0] ^= 1),
        (2, |c| c.advisors.bytes.first[1] ^= 1),
        (2, |c| c.advisors.bytes.first[2] ^= 1),
        (2, |c| c.advisors.bytes.required += 1),
        (3, |c| c.traits.rows.rows[0].leader_id += 20),
        (3, |c| c.traits.rows.rows[0].ordinal += 1),
        (3, |c| c.traits.rows.rows[0].token_id -= 1),
        (3, |c| c.traits.rows.rows[0].definition_ordinal -= 1),
        (3, |c| c.traits.rows.rows[0].token_start += 1),
        (3, |c| c.traits.rows.rows[0].token_len -= 1),
        (3, |c| c.traits.bytes.first[0] ^= 1),
        (3, |c| c.traits.bytes.required += 1),
        (0, |c| c.characters.rows.outcome = Outcome::Rows { len: 1 }),
        (1, |c| c.leaders.rows.outcome = Outcome::Rows { len: 1 }),
        (2, |c| c.advisors.rows.outcome = Outcome::Rows { len: 1 }),
        (3, |c| c.traits.rows.outcome = Outcome::Rows { len: 1 }),
        (0, |c| c.characters.rows.rows.swap(0, 1)),
        (1, |c| c.leaders.rows.rows.swap(0, 1)),
        (2, |c| c.advisors.rows.rows.swap(0, 1)),
        (3, |c| c.traits.rows.rows.swap(0, 1)),
    ];
    for &(changed, change) in changes {
        let first = character_shadow_fixture(9);
        let mut shadow = CharacterShadow::default();
        let cached = shared(&inputs(&first, &mut shadow, None, 1));
        let mut current = character_shadow_fixture(9);
        change(&mut current);
        let result = inputs(&current, &mut shadow, Some(&cached), 1);
        assert_canonical(&current, &result);
        for (index, output) in shared(&result).iter().enumerate() {
            assert_eq!(Arc::ptr_eq(&cached[index], output), index != changed);
        }
    }
}

