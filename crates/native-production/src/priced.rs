use std::collections::HashMap;
use std::sync::Arc;

use dataset::Shown;
use widget_core::Value;
use widget_core::model::Cell;

use crate::tree::{self, Id, Sum, Tree};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Price {
    Unpriced,
    NoDesign,
    Design(u32),
    Convoys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Entry {
    pub id: u32,
    pub source: u8,
    pub variant: u64,
}

pub(crate) struct Leaf {
    path: [u64; 3],
    depth: usize,
    nodes: [u32; 4],
    pub lost: Value,
    pub ic: Value,
    pub price: Price,
    pub entry: Option<(Entry, Option<Arc<str>>)>,
}

impl Leaf {
    pub(crate) fn new(codes: impl IntoIterator<Item = u64>, lost: Value, ic: Value, price: Price, entry: Option<(Entry, Option<Arc<str>>)>) -> Leaf {
        let mut path = [0; 3];
        let mut depth = 0;
        for (at, code) in codes.into_iter().enumerate() {
            path[at] = code;
            depth = at + 1;
        }
        Leaf { path, depth, nodes: [0; 4], lost, ic, price, entry }
    }

    fn ids(&self, slot: u32) -> impl Iterator<Item = Id> + use<> {
        let [a, b, c] = self.path;
        [(slot, 0, 0, 0), (slot, a, 0, 0), (slot, a, b, 0), (slot, a, b, c)].into_iter().take(self.depth + 1)
    }

    fn nodes(&self) -> &[u32] {
        &self.nodes[..=self.depth]
    }
}

struct Node {
    id: Id,
    sum: Sum,
    ic: Sum,
    value: Value,
    priced: Value,
    exact: bool,
}

pub(crate) struct Ledger {
    nodes: Vec<Node>,
    leaves: Vec<Leaf>,
    priced: HashMap<Price, Vec<u32>>,
    entries: HashMap<Entry, Option<u32>>,
    unpriced: &'static str,
}

const MOST_LEAVES: usize = 1 << 20;

impl Ledger {
    pub(crate) fn new(slot: u32, tree: Tree, mut leaves: Vec<Leaf>, inert: Vec<Entry>) -> Ledger {
        let unpriced = tree.unpriced();
        let exact = leaves.len() < MOST_LEAVES;
        let mut nodes: Vec<Node> = tree.into_sums(slot).into_iter().map(|(id, sum, ic)| Node { id, value: sum.value(), priced: ic.value(), sum, ic, exact }).collect();
        let at_id: HashMap<Id, u32> = (0_u32..).zip(&nodes).map(|(at, node)| (node.id, at)).collect();
        let mut priced: HashMap<Price, Vec<u32>> = HashMap::new();
        let mut entries: HashMap<Entry, Option<u32>> = inert.into_iter().map(|entry| (entry, None)).collect();
        for (at, leaf) in (0_u32..).zip(&mut leaves) {
            for (level, id) in leaf.ids(slot).enumerate() {
                leaf.nodes[level] = at_id[&id];
            }
            if !(tree::small(&leaf.lost) && tree::small(&leaf.ic)) {
                for &node in leaf.nodes() {
                    nodes[node as usize].exact = false;
                }
            }
            if matches!(leaf.price, Price::Design(_) | Price::Convoys) {
                priced.entry(leaf.price).or_default().push(at);
            }
            if let Some((entry, _)) = &leaf.entry {
                entries.insert(*entry, Some(at));
            }
        }
        Ledger { nodes, leaves, priced, entries, unpriced }
    }

    pub(crate) fn priced(&self, price: Price) -> &[u32] {
        self.priced.get(&price).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn entry(&self, entry: &Entry) -> Option<Option<u32>> {
        self.entries.get(entry).copied()
    }

    pub(crate) fn leaf(&self, at: u32) -> &Leaf {
        &self.leaves[at as usize]
    }

    pub(crate) fn update(&mut self, at: u32, lost: Value, ic: Value, touched: &mut Vec<u32>) -> bool {
        let leaf = &self.leaves[at as usize];
        if leaf.lost == lost && leaf.ic == ic {
            return true;
        }
        if !(tree::small(&lost) && tree::small(&ic)) {
            return false;
        }
        let (was_part, now_part) = (tree::part_ic(self.unpriced, &leaf.ic), tree::part_ic(self.unpriced, &ic));
        let depth = leaf.depth;
        for (level, &at) in leaf.nodes().iter().enumerate() {
            let node = &mut self.nodes[at as usize];
            let (was_ic, now_ic) = if level == depth { (&leaf.ic, &ic) } else { (&was_part, &now_part) };
            if !(node.exact && node.sum.shift(&leaf.lost, &lost) && node.ic.shift(was_ic, now_ic)) {
                return false;
            }
            touched.push(at);
        }
        let leaf = &mut self.leaves[at as usize];
        leaf.lost = lost;
        leaf.ic = ic;
        true
    }

    pub(crate) fn show(&mut self, shown: &mut Shown<Id>, mut touched: Vec<u32>, value_at: usize, ic_at: usize) {
        touched.sort_unstable();
        touched.dedup();
        for at in touched {
            let node = &mut self.nodes[at as usize];
            let value = node.sum.value();
            if value != node.value {
                shown.set_cell(node.id, value_at, Cell::Value(value.clone()));
                node.value = value;
            }
            let priced = node.ic.value();
            if priced != node.priced {
                shown.set_cell(node.id, ic_at, Cell::Value(priced.clone()));
                node.priced = priced;
            }
        }
    }
}
