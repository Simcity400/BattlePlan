use super::EntityDefinition;
use content_reader_layers::kept::Table;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, Default)]
pub(super) struct Entities {
    rows: Option<Table>,
}

impl Entities {
    pub(super) fn freeze(
        definitions: impl ExactSizeIterator<Item = (String, EntityDefinition)>,
    ) -> Self {
        let mut bytes = Vec::new();
        Table::write(&mut bytes, definitions.map(|(name, definition)| {
            (name, rmp_serde::to_vec(&definition).expect("encode an in-memory entity definition"))
        }));
        bytes.shrink_to_fit();
        let (rows, _) = Table::read(&Arc::new(bytes), 0).expect("index just-written entity definitions");
        Self { rows: Some(rows) }
    }

    pub(super) fn len(&self) -> usize {
        self.rows.as_ref().map_or(0, Table::len)
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        (0..self.len()).map(|index| {
            let key = self.rows.as_ref().and_then(|rows| rows.key(index)).expect("entity index row");
            std::str::from_utf8(key).expect("in-memory entity name")
        })
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.index(name).is_some()
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.rows.as_ref()?.find(name.as_bytes())
    }

    pub(super) fn raw_bytes(&self) -> Option<&[u8]> {
        self.rows.as_ref().map(Table::raw_bytes)
    }

    pub(super) fn from_raw_bytes(bytes: Option<Vec<u8>>) -> Option<Self> {
        let Some(bytes) = bytes else {
            return Some(Self { rows: None });
        };
        let (rows, end) = Table::read(&Arc::new(bytes), 0).ok()?;
        (end == rows.raw_bytes().len()).then_some(Self { rows: Some(rows) })
    }

    pub(super) fn job(&self) -> Job<'_> {
        Job { entities: self, bodies: OnceLock::new() }
    }
}

pub(super) struct Job<'a> {
    entities: &'a Entities,
    bodies: OnceLock<Box<[OnceLock<Box<EntityDefinition>>]>>,
}

impl Job<'_> {
    pub(super) fn len(&self) -> usize {
        self.entities.len()
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.entities.contains(name)
    }

    pub(super) fn get(&self, name: &str) -> Option<&EntityDefinition> {
        self.entities.index(name).map(|index| self.get_index(index))
    }

    pub(super) fn prepared(&self, name: &str) -> Option<&EntityDefinition> {
        let index = self.entities.index(name)?;
        self.bodies.get()?.get(index)?.get().map(Box::as_ref)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &EntityDefinition> {
        (0..self.len()).map(|index| self.get_index(index))
    }

    fn get_index(&self, index: usize) -> &EntityDefinition {
        let bodies = self.bodies.get_or_init(|| {
            std::iter::repeat_with(OnceLock::new).take(self.len()).collect()
        });
        bodies[index].get_or_init(|| {
            let bytes = self.entities.rows.as_ref().and_then(|rows| rows.value(index))
                .expect("indexed entity definition");
            Box::new(rmp_serde::from_slice(bytes).expect("decode a just-written entity definition"))
        })
    }
}
