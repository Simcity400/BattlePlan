use super::{Block, Game, ResearchHistory, Result, Snapshot, text_value};
use engine_native::cpdx_lexer::TOKEN_NAME_STRIDE;
use engine_native_memory::{
    Memory,
    cpdx_array::{self, Array},
};
use engine_sites::Rva;
use replay_data::{
    cadence,
    rows::{LexicalTokenRow, TableId, TableRows},
};

const TOKEN_NAMES: Rva = Rva(0x4817d30);
const STATIC_MAXIMUM: usize = 0x18;
const DYNAMIC_TOKENS: usize = 0x20;
const DYNAMIC_TOKEN_STRIDE: usize = 0x48;
const MAXIMUM: usize = 0x38;
const WRITER: usize = 0x44;
const INITIALIZED: usize = 0x4c;

#[derive(PartialEq, Eq)]
pub(super) struct Dictionary {
    names: Array,
    maximum: u32,
    dynamic: Array,
    names_capacity: u32,
    dynamic_capacity: u32,
}

impl Dictionary {
    pub(super) fn read(game: &Game) -> Result<Self> {
        let address = game.site(TOKEN_NAMES)?;
        let busy = "native lexer writer active";
        if game.field::<u32>(address, WRITER)? != 0 {
            return Err(busy);
        }
        let header = Block::<{ INITIALIZED + 1 }>::read(game, address)?;
        if game.field::<u32>(address, WRITER)? != 0 || header.field::<u32>(WRITER)? != 0 {
            return Err(busy);
        }
        if header.field::<u8>(INITIALIZED)? != 1 {
            return Err("native lexer uninitialized");
        }
        let names = Array::from_header(header.field(0)?, TOKEN_NAME_STRIDE)
            .ok_or("invalid native lexer names")?;
        let dynamic = Array::from_header(header.field(DYNAMIC_TOKENS)?, DYNAMIC_TOKEN_STRIDE)
            .ok_or("invalid native lexer dynamic tokens")?;
        let maximum = header.field(MAXIMUM)?;
        let static_maximum = header.field::<u32>(STATIC_MAXIMUM)?;
        if maximum >= names.count || static_maximum.checked_add(dynamic.count) != Some(maximum) {
            return Err("inconsistent native lexer token counts");
        }
        Ok(Self {
            names,
            maximum,
            dynamic,
            names_capacity: header.field(cpdx_array::CAPACITY)?,
            dynamic_capacity: header.field(DYNAMIC_TOKENS + cpdx_array::CAPACITY)?,
        })
    }

    pub(super) fn literal(&self, game: &Game, token: u32) -> Result<Vec<u8>> {
        let address = self
            .names
            .element(token, TOKEN_NAME_STRIDE)
            .filter(|_| token <= self.maximum)
            .ok_or("native lexer token outside dictionary")?;
        game.text(address)
    }

    fn tokens(&self, game: &Game) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut page = [0; 4096];
        for first in (0..=self.maximum).step_by(page.len() / TOKEN_NAME_STRIDE) {
            let address = self
                .names
                .element(first, TOKEN_NAME_STRIDE)
                .ok_or("native lexer token outside dictionary")?;
            let remaining = (self.maximum - first + 1) as usize;
            let bytes = page.len().min(remaining * TOKEN_NAME_STRIDE);
            if !game.copy(address, &mut page[..bytes]) {
                return Err("native lexer token names unreadable");
            }
            for (index, &header) in page[..bytes]
                .as_chunks::<TOKEN_NAME_STRIDE>()
                .0
                .iter()
                .enumerate()
            {
                let literal = text_value(game, address + index * TOKEN_NAME_STRIDE, Block(header))?;
                rows.push(LexicalTokenRow {
                    token: first + index as u32,
                    literal,
                });
            }
        }
        if Self::read(game)? != *self {
            return Err("native lexer changed during copy");
        }
        Ok(TableRows::LexicalTokens(rows))
    }
}

impl Game {
    pub(super) fn lexical_tokens(
        &self,
        previous: Option<&ResearchHistory>,
        snapshot: &mut Snapshot,
    ) {
        let result = Dictionary::read(self).and_then(|dictionary| {
            let maximum = Some(dictionary.maximum);
            let rows = if previous.and_then(|history| history.lexical_max) == maximum {
                Err(cadence::SKIPPED_REASON)
            } else {
                Ok(dictionary.tokens(self)?)
            };
            snapshot.research.lexical_max = maximum;
            rows
        });
        snapshot.record(TableId::LexicalTokens, result);
    }
}
