#[derive(Clone, Copy, Debug)]
pub enum ReworkTarget {
    Archetype,
    Design { parent: Option<bool>, shared_ship_root: Option<bool>, domestic: Option<bool> },
}
