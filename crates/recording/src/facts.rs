use std::sync::Arc;

pub use recording_format::{FACT_TABLE, Fact, FactTable};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pack {
    Table(FactTable),
    Raw(Arc<Vec<u8>>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactPack {
    pub name: String,
    pub format: u32,
    pub pack: Pack,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub packs: Vec<FactPack>,
}

impl Facts {
    pub fn pack(&self, name: &str) -> Option<&FactPack> {
        self.packs.iter().find(|pack| pack.name == name)
    }

    pub fn table(&self, name: &str) -> Option<&FactTable> {
        match &self.pack(name)?.pack {
            Pack::Table(table) => Some(table),
            Pack::Raw(_) => None,
        }
    }

    pub fn raw(&self, name: &str) -> Option<(u32, &[u8])> {
        let held = self.pack(name)?;
        match &held.pack {
            Pack::Raw(bytes) => Some((held.format, bytes)),
            Pack::Table(_) => None,
        }
    }

    pub fn shared(&self, name: &str) -> Option<(u32, Arc<Vec<u8>>)> {
        let held = self.pack(name)?;
        match &held.pack {
            Pack::Raw(bytes) => Some((held.format, Arc::clone(bytes))),
            Pack::Table(_) => None,
        }
    }

    pub fn held(&self) -> usize {
        self.packs
            .iter()
            .map(|pack| match &pack.pack {
                Pack::Raw(bytes) => bytes.capacity(),
                Pack::Table(table) => table.rows.iter().map(|(_, facts)| facts.len() * std::mem::size_of::<Fact>() + 16).sum::<usize>() + table.columns.iter().map(String::capacity).sum::<usize>(),
            })
            .sum()
    }
}
