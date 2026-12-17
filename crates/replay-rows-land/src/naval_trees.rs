pub use engine_reference_values::native_values::naval_modifiers::KEYS;
pub use game_base::naval_modifier_trees::{Kind, SideSource};

use crate::{
    ModifierBreakdownNode, NavalCombatSideDetails, NavalModifierTreeRow, NavalShipModifierSource,
    NavalShipWeaponContext,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Owner {
    pub kind: Kind,
    pub owner: u64,
    pub sub: u32,
}

impl Owner {
    pub const fn new(kind: Kind, owner: u64, sub: u32) -> Self {
        Self { kind, owner, sub }
    }

    pub const fn key(self) -> u128 {
        (self.kind as u8 as u128) << 96 | (self.owner as u128) << 32 | self.sub as u128
    }
}

pub fn ship_source(
    ship: u64,
    context: &NavalShipWeaponContext,
    source: &NavalShipModifierSource,
) -> Option<Owner> {
    game_base::naval_modifier_trees::ship_owner(
        source.scope,
        source.index,
        source.selector,
        source.reference,
        ship,
        context.task_force,
        context.country,
        context.commander,
        context.ship_class,
        context.subunit,
    )
    .map(|(kind, owner, sub)| Owner::new(kind, owner, sub))
}

pub fn side_source(
    combat: u64,
    side: &NavalCombatSideDetails,
    opposing: &NavalCombatSideDetails,
    source: SideSource,
) -> Option<Owner> {
    game_base::naval_modifier_trees::side_owner(
        source,
        combat,
        side.summary.countries.first().copied(),
        side.commander,
        opposing.commander,
    )
    .map(|(kind, owner, sub)| Owner::new(kind, owner, sub))
}

pub fn side_sources(key: u32) -> &'static [SideSource] {
    match key {
        0x1b3 => &[SideSource::Country],
        0x5a => &[
            SideSource::Country,
            SideSource::Weather,
            SideSource::Terrain,
            SideSource::OpposingCommander,
        ],
        _ => &[
            SideSource::Country,
            SideSource::Weather,
            SideSource::Terrain,
            SideSource::Commander,
        ],
    }
}

#[derive(Clone, Copy)]
pub struct Trees<'a> {
    rows: &'a [NavalModifierTreeRow],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tree<'a> {
    Nodes(&'a [ModifierBreakdownNode]),
    Empty,
}

impl<'a> Tree<'a> {
    pub fn root(self) -> i64 {
        match self {
            Self::Nodes(nodes) => nodes.first().map_or(0, |node| node.value),
            Self::Empty => 0,
        }
    }

    pub fn nodes(self) -> &'a [ModifierBreakdownNode] {
        match self {
            Self::Nodes(nodes) => nodes,
            Self::Empty => &[],
        }
    }
}

impl<'a> Trees<'a> {
    pub fn new(rows: &'a [NavalModifierTreeRow]) -> Option<Self> {
        rows.windows(2)
            .all(|pair| pair[0].key() < pair[1].key())
            .then_some(Self { rows })
    }

    pub fn row(&self, owner: Owner) -> Option<&'a NavalModifierTreeRow> {
        let key = owner.key();
        self.rows
            .binary_search_by_key(&key, NavalModifierTreeRow::key)
            .ok()
            .map(|index| &self.rows[index])
    }

    pub fn tree(&self, owner: Owner, key: u32) -> Tree<'a> {
        self.row(owner)
            .and_then(|row| row.trees.iter().find(|tree| tree.key == key))
            .map_or(Tree::Empty, |tree| Tree::Nodes(&tree.nodes))
    }
}
