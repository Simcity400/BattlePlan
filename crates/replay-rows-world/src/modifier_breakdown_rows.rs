use super::*;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalModifierUse {
    pub combat: u64,
    pub side: u8,
    pub battle_slot: u32,
    pub source_scope: u8,
    pub source_index: u32,
    pub order: u32,
}
value_struct!(NavalModifierUse {
    combat: u64,
    side: u8,
    battle_slot: u32,
    source_scope: u8,
    source_index: u32,
    order: u32
});
impl OpaqueValue for NavalModifierUse {}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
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
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct ReserveModifierBreakdownRow {
    pub kind: u8,
    pub owner: u64,
    pub nodes: Vec<ModifierBreakdownNode>,
}
typed_codec!(ReserveModifierBreakdownRow, 72, |row| (row.kind as u128) << 64 | row.owner as u128,
|key| Self { kind: (key >> 64) as u8, owner: key as u64, ..Default::default() },
{ 0 => (nodes): Opaque }, |row| {
   if row.kind > 2 || (row.kind == 0 && row.owner > u32::MAX as u64) {
       return Err(invalid("invalid reserve modifier source identity"));
   }
   check_tree(&row.nodes)
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct ReserveModifierTreeRow {
    pub kind: u8,
    pub owner: u64,
    pub name: Vec<u8>,
    pub nodes: Option<Vec<ModifierBreakdownNode>>,
}
typed_codec!(ReserveModifierTreeRow, 72, |row| (row.kind as u128) << 64 | row.owner as u128,
|key| Self { kind: (key >> 64) as u8, owner: key as u64, ..Default::default() },
{ 0 => (name): Bytes, 1 => (nodes): Opaque }, |row| {
   if row.kind > 2 || (row.kind == 0 && row.owner > u32::MAX as u64) {
       return Err(invalid("invalid reserve modifier source identity"));
   }
   if (row.kind == 0 || row.nodes.is_none()) && !row.name.is_empty() {
       return Err(invalid("only a read commander reserve source has a name"));
   }
   match &row.nodes {
       Some(nodes) => check_tree(nodes),
       None => Ok(()),
   }
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct PowerBalanceModifierBreakdownRow {
    pub record: u32,
    pub sources: Vec<Vec<u8>>,
    pub daily: Vec<ModifierBreakdownNode>,
    pub weekly: Vec<ModifierBreakdownNode>,
}
typed_codec!(PowerBalanceModifierBreakdownRow, 32, |row| row.record as u128,
|key| Self { record: key as u32, ..Default::default() },
{ 0 => (sources): Opaque, 1 => (daily): Opaque, 2 => (weekly): Opaque }, |row| {
   if row.daily.is_empty() != row.weekly.is_empty() {
       return Err(invalid("power balance witness trees are read together"));
   }
   if row.daily.is_empty() {
       return Ok(());
   }
   check_tree(&row.daily)?;
   check_tree(&row.weekly)
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct NavalModifierBreakdownRow {
    pub accumulator: u64,
    pub key: u32,
    pub uses: Vec<NavalModifierUse>,
    pub nodes: Vec<ModifierBreakdownNode>,
}
typed_codec!(NavalModifierBreakdownRow, 96,
|row| (row.accumulator as u128) << 32 | row.key as u128,
|key| Self { accumulator: (key >> 32) as u64, key: key as u32, ..Default::default() },
{ 0 => (uses): Opaque, 1 => (nodes): Opaque },
|row| {
    if row.uses.is_empty()
        || row.uses.iter().any(|usage| usage.side > 1)
    { return Err(invalid("invalid naval modifier source identity")); }
    check_tree(&row.nodes)
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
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
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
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

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "test-support", derive(replay_spool::Spooled))]
pub struct AttritionModifierBreakdownRow {
    pub accumulator: u64,
    pub key: u32,
    pub nodes: Option<Vec<ModifierBreakdownNode>>,
}
typed_codec!(AttritionModifierBreakdownRow, 96,
|row| (row.accumulator as u128) << 32 | row.key as u128,
|key| Self { accumulator: (key >> 32) as u64, key: key as u32, ..Default::default() },
{ 0 => (nodes): Opaque }, |row| {
    if let Some(nodes) = &row.nodes { check_tree(nodes)?; }
    Ok(())
});
