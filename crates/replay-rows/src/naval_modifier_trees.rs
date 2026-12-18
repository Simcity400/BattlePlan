use super::*;
use crate::value::value_struct;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalModifierKeyTree {
    pub key: u32,
    pub nodes: Vec<ModifierBreakdownNode>,
}
value_struct!(NavalModifierKeyTree {
    key: u32,
    nodes: Vec<ModifierBreakdownNode>
});
impl OpaqueValue for NavalModifierKeyTree {}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalModifierTreeRow {
    pub kind: u8,
    pub owner: u64,
    pub sub: u32,
    pub trees: Vec<NavalModifierKeyTree>,
}
typed_codec!(NavalModifierTreeRow, 104,
|row| (row.kind as u128) << 96 | (row.owner as u128) << 32 | row.sub as u128,
|key| Self { kind: (key >> 96) as u8, owner: (key >> 32) as u64, sub: key as u32, ..Default::default() },
{ 0 => (trees): Opaque },
|row| check_naval_trees(row.kind, &row.trees));

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalModifierTreeSampleRow {
    pub combat: u64,
    pub side: u8,
    pub battle_slot: u32,
    pub ordinal: u16,
    pub scope: u8,
    pub kind: u8,
    pub owner: u64,
    pub sub: u32,
    pub trees: Vec<NavalModifierKeyTree>,
}
typed_codec!(NavalModifierTreeSampleRow, 120,
|row| (row.combat as u128) << 56 | (row.side as u128) << 48 | (row.battle_slot as u128) << 16 | row.ordinal as u128,
|key| Self { combat: (key >> 56) as u64, side: (key >> 48) as u8, battle_slot: (key >> 16) as u32, ordinal: key as u16, ..Default::default() },
{ 0 => (scope): U8, 1 => (kind): U8, 2 => (owner): U64, 3 => (sub): U32, 4 => (trees): Opaque },
|row| {
    if row.side > 1 { return Err(invalid("invalid naval tree sample side")); }
    check_naval_trees(row.kind, &row.trees)
});

fn check_naval_trees(kind: u8, trees: &[NavalModifierKeyTree]) -> io::Result<()> {
    if game_base::naval_modifier_trees::Kind::from_u8(kind).is_none() {
        return Err(invalid("unknown naval modifier source kind"));
    }
    let mut previous = None;
    for tree in trees {
        if previous.is_some_and(|key| key >= tree.key) {
            return Err(invalid("naval modifier tree keys are not ascending"));
        }
        previous = Some(tree.key);
        if tree.nodes.is_empty() {
            return Err(invalid("naval modifier key tree is empty"));
        }
        check_tree(&tree.nodes)?;
    }
    Ok(())
}
