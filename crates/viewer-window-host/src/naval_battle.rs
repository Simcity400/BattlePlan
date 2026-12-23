use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Column {
    Screen,
    Battle,
    Carrier,
    Hidden,
    Visible,
    Reserve,
    Sunk,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Ships {
    pub column: Column,
    pub sprite: String,
    pub count: u32,
    pub strength: i32,
    pub organisation: i32,
    pub escape: Option<i32>,
    pub leaving: bool,
    pub pride: bool,
    pub unknown: bool,
    pub flag: Option<Picture>,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Planes {
    pub icons: Vec<String>,
    pub flying: u32,
    pub full: u32,
    pub grounded: bool,
    pub flag: Option<Picture>,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Admiral {
    pub name: String,
    pub skills: [i32; 4],
    pub traits: Vec<String>,
    pub portrait: Option<Picture>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Figures {
    pub light_guns: String,
    pub heavy_guns: String,
    pub torpedoes: String,
    pub depth_charges: String,
    pub anti_air: String,
    pub positioning: String,
    pub capital_screening: String,
    pub carrier_screening: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Side {
    pub admiral: Option<Admiral>,
    pub flag: Option<Picture>,
    pub figures: Figures,
    pub crowded: bool,
    pub ships: Vec<Ships>,
    pub planes: Vec<Planes>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shown {
    pub title: String,
    pub terrain: String,
    pub night: bool,
    pub weather: Vec<String>,
    pub balance: i32,
    pub sides: [Side; 2],
}
