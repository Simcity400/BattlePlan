use std::collections::HashMap;
use std::sync::Arc;

use dataset::Shown;
use dataset::keyed::Keyed;
use widget_data::{Reason, Value};
use widget_data::model::Cell;

use crate::tree::{self, CategoryPalette, Id, Part, Sum, Tree};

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
    at_id: HashMap<Id, u32>,
    marks: Vec<u32>,
    epoch: u32,
    leaves: Vec<Leaf>,
    priced: HashMap<Price, Vec<u32>>,
    entries: HashMap<Entry, Option<u32>>,
    has_placeholder: bool,
    unpriced: &'static str,
    bound: Option<Reason>,
}

const MOST_LEAVES: usize = 1 << 20;

impl Ledger {
    pub(crate) fn new(slot: u32, tree: Tree, mut leaves: Vec<Leaf>, inert: Vec<Entry>, has_placeholder: bool) -> Ledger {
        let unpriced = tree.unpriced();
        let bound = tree.bound().cloned();
        let has_placeholder = has_placeholder || tree.is_empty();
        let exact = leaves.len() < MOST_LEAVES;
        let mut nodes: Vec<Node> = tree.into_sums(slot).into_iter().map(|(id, sum, ic)| Node { id, value: sum.value(), priced: ic.value(), sum, ic, exact }).collect();
        let marks = vec![0; nodes.len()];
        let mut at_id: HashMap<Id, u32> = HashMap::with_capacity(nodes.len());
        for (at, node) in (0_u32..).zip(&nodes) {
            at_id.insert(node.id, at);
        }
        let mut priced: HashMap<Price, Vec<u32>> = HashMap::new();
        let mut entries: HashMap<Entry, Option<u32>> = HashMap::with_capacity(inert.len() + leaves.len());
        for entry in inert {
            entries.insert(entry, None);
        }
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
        Ledger { nodes, at_id, marks, epoch: 0, leaves, priced, entries, has_placeholder, unpriced, bound }
    }

    pub(crate) fn can_insert(&self) -> bool {
        !self.has_placeholder && self.leaves.len() + 1 < MOST_LEAVES
    }

    #[expect(clippy::too_many_arguments, reason = "inserting a single newly seen loss leaf updates the ledger, emitted row index, shown table and row keys together")]
    pub(crate) fn insert_leaf(
        &mut self,
        slot: u32,
        owner: &str,
        path: &[&Arc<Part>],
        lost: Value,
        ic: Value,
        price: Price,
        entry: (Entry, Option<Arc<str>>),
        shown: &mut Shown<Id>,
        keyed: &mut Keyed,
        palette: &CategoryPalette,
        emitted: &mut Vec<Id>,
        touched: &mut Vec<u32>,
        value_at: usize,
        ic_at: usize,
    ) -> bool {
        if !self.can_insert() || path.is_empty() || path.len() > 3 || self.entries.contains_key(&entry.0) {
            return false;
        }
        if !(tree::small(&lost) && tree::small(&ic)) {
            return false;
        }
        let mut codes = [0_u64; 3];
        for (at, part) in path.iter().enumerate() {
            codes[at] = part.code;
        }
        let ids = [(slot, 0, 0, 0), (slot, codes[0], 0, 0), (slot, codes[0], codes[1], 0), (slot, codes[0], codes[1], codes[2])];
        let depth = path.len();
        if self.at_id.contains_key(&ids[depth]) {
            return false;
        }
        let part_ic = tree::part_ic(self.unpriced, &lost, &ic);
        for (level, &id) in ids[..=depth].iter().enumerate() {
            if let Some(&node_at) = self.at_id.get(&id) {
                let node = &self.nodes[node_at as usize];
                let ic_val = if level == depth { &ic } else { &part_ic };
                if !(node.exact && node.sum.can_add(&lost) && node.ic.can_add(ic_val)) {
                    return false;
                }
            }
        }
        self.begin_batch();
        touched.clear();
        let epoch = self.epoch;
        let mut leaf_nodes = [0_u32; 4];
        for (level, &id) in ids[..=depth].iter().enumerate() {
            let ic_val = if level == depth { &ic } else { &part_ic };
            if let Some(&node_at) = self.at_id.get(&id) {
                let idx = node_at as usize;
                let node = &mut self.nodes[idx];
                node.sum.add(&lost);
                node.ic.add_ic(ic_val);
                if self.marks[idx] != epoch {
                    self.marks[idx] = epoch;
                    touched.push(node_at);
                }
                leaf_nodes[level] = node_at;
            } else {
                let mut sum = Sum::default();
                sum.add(&lost);
                let mut ic_sum = Sum::default();
                ic_sum.add_ic(ic_val);
                if let Some(why) = &self.bound {
                    sum.at_least_if_measured(why);
                    ic_sum.at_least_unless_partial(why);
                }
                let value = sum.value();
                let priced = ic_sum.value();
                let node_at = u32::try_from(self.nodes.len()).expect("ledger node count fits in u32");
                self.nodes.push(Node { id, sum, ic: ic_sum, value: value.clone(), priced: priced.clone(), exact: true });
                self.marks.push(0);
                self.at_id.insert(id, node_at);
                if let Err(pos) = emitted.binary_search(&id) {
                    emitted.insert(pos, id);
                }
                let joined_parent;
                let parent = match level {
                    1 => None,
                    2 => Some(path[0].key.as_str()),
                    3 => {
                        joined_parent = format!("{}/{}", path[0].key, path[1].key);
                        Some(joined_parent.as_str())
                    }
                    _ => unreachable!("level 0 whole node already exists in the ledger"),
                };
                tree::emit_part(shown, keyed, palette, None, id, owner, parent, path[level - 1], value, priced);
                leaf_nodes[level] = node_at;
            }
        }
        let entry_key = entry.0;
        let leaf_at = u32::try_from(self.leaves.len()).expect("ledger leaf count fits in u32");
        self.leaves.push(Leaf { path: codes, depth, nodes: leaf_nodes, lost, ic, price, entry: Some(entry) });
        if matches!(price, Price::Design(_) | Price::Convoys) {
            self.priced.entry(price).or_default().push(leaf_at);
        }
        self.entries.insert(entry_key, Some(leaf_at));
        self.show(shown, touched, value_at, ic_at);
        true
    }

    pub(crate) fn begin_batch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.marks.fill(0);
            self.epoch = 1;
        }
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

    pub(crate) fn update(&mut self, at: u32, lost: Option<Value>, ic: Value, touched: &mut Vec<u32>) -> bool {
        let leaf = &self.leaves[at as usize];
        let lost_changed = lost.as_ref().is_some_and(|now| *now != leaf.lost);
        let ic_changed = leaf.ic != ic;
        if !lost_changed && !ic_changed {
            return true;
        }
        if (lost_changed && !lost.as_ref().is_none_or(tree::small)) || (ic_changed && !tree::small(&ic)) {
            return false;
        }
        let depth = leaf.depth;
        let epoch = self.epoch;
        for (level, &node_at) in leaf.nodes().iter().enumerate() {
            let idx = node_at as usize;
            let node = &mut self.nodes[idx];
            if !node.exact {
                return false;
            }
            if let Some(now_lost) = lost.as_ref().filter(|_| lost_changed)
                && !node.sum.shift(&leaf.lost, now_lost)
            {
                return false;
            }
            if ic_changed {
                let shifted = if level == depth { node.ic.shift(&leaf.ic, &ic) } else { node.ic.shift_part_ic(&leaf.ic, &ic) };
                if !shifted {
                    return false;
                }
            }
            if self.marks[idx] != epoch {
                self.marks[idx] = epoch;
                touched.push(node_at);
            }
        }
        let leaf = &mut self.leaves[at as usize];
        if let Some(now_lost) = lost.filter(|_| lost_changed) {
            leaf.lost = now_lost;
        }
        if ic_changed {
            leaf.ic = ic;
        }
        true
    }

    pub(crate) fn show(&mut self, shown: &mut Shown<Id>, touched: &mut Vec<u32>, value_at: usize, ic_at: usize) {
        if touched.len() > 1 {
            touched.sort_unstable();
        }
        for &at in touched.iter() {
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
        touched.clear();
    }
}
