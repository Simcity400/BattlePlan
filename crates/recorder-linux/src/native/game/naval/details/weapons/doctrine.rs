use super::{Game, HashMap, Result, Rva, Ship, Source, source};
use crate::native::game::{Block, lexical::Dictionary, ordered};

const DOCTRINE_SENTINEL: usize = 0x648;
const GENERATORS: [Rva; 2] = [Rva(0x454f588), Rva(0x454f580)];
const MODIFIER_MAP: Rva = Rva(0x454fa20);

#[derive(Default)]
pub(super) struct Keys {
    modifiers: Option<HashMap<Vec<u8>, u32>>,
    selectors: HashMap<u32, [u32; 2]>,
}

impl Keys {
    pub(super) fn read(&mut self, game: &Game, selector: u32) -> Result<[u32; 2]> {
        if let Some(keys) = self.selectors.get(&selector) {
            return Ok(*keys);
        }
        let names = Dictionary::read(game)?;
        let modifiers = match &self.modifiers {
            Some(modifiers) => modifiers,
            None => self.modifiers.insert(modifier_names(game, &names)?),
        };
        let selected = names.literal(game, selector)?;
        let mut keys = [0; 2];
        for (key, site) in keys.iter_mut().zip(GENERATORS) {
            let generator = game.pointer(game.site(site)?, 0)?;
            let mut text = game.text(generator + 0x10)?;
            text.extend_from_slice(&selected);
            text.extend_from_slice(&game.text(generator + 0x30)?);
            *key = modifiers.get(&text).copied().unwrap_or(0);
        }
        if Dictionary::read(game)? != names {
            return Err("native naval doctrine lexer changed during capture");
        }
        self.selectors.insert(selector, keys);
        Ok(keys)
    }
}

// libstdc++ links the unordered map's nodes from _M_before_begin, independent
// of bucket order. The payload is a lexical token followed by a modifier key.
fn modifier_names(game: &Game, dictionary: &Dictionary) -> Result<HashMap<Vec<u8>, u32>> {
    let map = game.site(MODIFIER_MAP)?;
    let header = Block::<32>::read(game, map)?;
    let mut node = header.pointer(0x10)?;
    let mut names = HashMap::new();
    for _ in 0..header.field::<u64>(0x18)? {
        if node == 0 {
            return Err("native naval modifier map ended early");
        }
        let item = Block::<16>::read(game, node)?;
        let name = dictionary.literal(game, item.field(8)?)?;
        if names.insert(name, item.field(12)?).is_some() {
            return Err("duplicate native naval modifier token");
        }
        node = item.pointer(0)?;
    }
    if node != 0 || Block::<32>::read(game, map)?.0 != header.0 {
        return Err("native naval modifier map changed during capture");
    }
    Ok(names)
}

impl Ship<'_, '_> {
    pub(super) fn doctrine(&mut self) -> Result<()> {
        let game = self.capture.game;
        walk(game, self.task, |mut row, modifier| {
            row.dynamic_keys = self.capture.keys.read(game, row.selector)?;
            self.modifier(row, modifier)
        })
    }
}

pub(super) fn walk(
    game: &Game,
    task: usize,
    mut visit: impl FnMut(Source, usize) -> Result<()>,
) -> Result<()> {
    let sentinel = task + DOCTRINE_SENTINEL;
    let header = Block::<40>::read(game, sentinel)?;
    let mut previous = None;
    ordered::walk::<0x38, _>(game, sentinel, &header.0, |index, _, node| {
        let key = node.field::<i32>(0x20)?;
        if previous.is_some_and(|last| last >= key) {
            return Err("native naval doctrine key order invalid");
        }
        previous = Some(key);
        let selector = key as u32;
        let modifier = node.pointer(0x30)?;
        visit(
            Source {
                index: u32::try_from(index).map_err(|_| "native naval doctrine index overflow")?,
                selector,
                weights: [
                    i64::from(node.field::<i32>(0x2c)?),
                    i64::from(node.field::<i32>(0x28)?),
                ],
                ..source(4)
            },
            modifier,
        )
    })
}
