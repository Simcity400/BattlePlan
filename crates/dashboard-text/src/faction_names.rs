
use content_reader_politics::faction_templates::Catalog;
pub use content_reader_politics::faction_templates::bound_name;
use content_reader_localisation::localisation::Localisation;
use replay_data::{
    
    rows::LexicalTokenRow,
    rows::TableRows,
    rows::TableSchema,
    rows::{column, mask, tables},
};
use replay_frame::frame::{HourFrame, OperandStatus, SharedView, TableView, Tables};
use std::{
    collections::{BTreeMap},
    io,
    sync::{
        OnceLock, 
        atomic::{AtomicUsize, Ordering},
    },
};

pub fn template_spelling(
    frame: &dyn replay_frame::frame::RecordedSource,
    token: Option<u32>,
) -> Result<Option<String>, String> {
    let Some(token) = token else {
        return Ok(None);
    };
    crate::triggers::inputs::row(tables::LexicalTokens::ID, LITERAL, u128::from(token));
    crate::triggers::inputs::unrecorded(|| {
        let lexical = frame
            .lexical()
            .map_err(|reason| format!("lexical tokens is not recorded completely: {reason}"))?;
        let index = lexical
            .binary_search_by_key(&token, |row| row.token)
            .map_err(|_| format!("Faction template token {token} has no lexical tokens spelling"))?;
        String::from_utf8(lexical[index].literal.clone())
            .map(Some)
            .map_err(|_| format!("Faction template token {token} is not UTF-8"))
    })
}

const LITERAL: u64 = mask::<LexicalTokenRow>(&["literal"]);
const LITERAL_COLUMN: usize = column::<LexicalTokenRow>("literal");

pub(crate) fn template_spelling_in<F: Tables + ?Sized>(
    frame: &F,
    token: Option<u32>,
) -> Result<Option<String>, String> {
    let Some(token) = token else {
        return Ok(None);
    };
    let lexical = frame
        .complete_rows::<tables::LexicalTokens>(LITERAL)
        .map_err(|reason| format!("lexical tokens is not recorded completely: {reason}"))?;
    let literal = lexical
        .text(u128::from(token), |row| &row.literal, LITERAL_COLUMN)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("Faction template token {token} has no lexical tokens spelling"))?;
    String::from_utf8(literal.to_vec())
        .map(Some)
        .map_err(|_| format!("Faction template token {token} is not UTF-8"))
}

fn reverse<'r>(
    rows: impl IntoIterator<Item = io::Result<(u32, &'r [u8])>>,
) -> Result<BTreeMap<Vec<u8>, Result<u32, String>>, String> {
    let rows = rows.into_iter().collect::<io::Result<Vec<_>>>().map_err(|error| error.to_string())?;
    Ok(game_base::lexicon::spellings(rows))
}

fn unrecorded(status: OperandStatus<'_>) -> Option<String> {
    match status {
        OperandStatus::Complete => None,
        OperandStatus::Unavailable(reason) => Some(format!(
            "lexical tokens is not recorded completely: {reason}"
        )),
        OperandStatus::Truncated(missing) | OperandStatus::TruncatedWrongLayout(missing) => Some(
            format!("lexical tokens is not recorded completely: {missing} rows missing"),
        ),
        _ => Some("lexical tokens has the wrong table layout".into()),
    }
}

const LEXICAL_LINEAR_LIMIT: usize = 4;

fn scan_token_of<'r>(
    rows: impl IntoIterator<Item = io::Result<(u32, &'r [u8])>>,
    name: &[u8],
) -> Result<Option<u32>, String> {
    let mut found: Option<u32> = None;
    let mut duplicate: Option<Vec<u8>> = None;
    for row in rows {
        let (token, literal) = row.map_err(|error| error.to_string())?;
        if literal.eq_ignore_ascii_case(name) {
            if found.is_some() {
                duplicate = Some(literal.to_vec());
            } else {
                found = Some(token);
            }
        }
    }
    if let Some(literal) = duplicate {
        return Err(format!("{} names several lexer tokens", String::from_utf8_lossy(&literal)));
    }
    Ok(found)
}



pub fn name(
    literal: &[u8],
    template: Result<Option<&str>, String>,
    templates: Result<&Catalog, String>,
    localisation: &Localisation,
    recorded_language: &str,
    token_of: impl FnMut(&[u8]) -> Result<Option<u32>, String>,
) -> Result<String, String> {
    if !literal.is_empty() {
        return crate::scripted_text::stored_text(
            localisation,
            recorded_language,
            literal,
            "faction name",
        );
    }
    let Some(token) = template? else {
        return Ok(String::new());
    };
    let bound = templates?
        .get(token)?
        .ok_or_else(|| format!("Faction template {token:?} is not in the recorded content"))?;
    if bound.is_empty() {
        return Ok(String::new());
    }
    bound_name(bound, localisation, token_of)
        .map_err(|why| format!("Faction template {token:?}: {why}"))
}

type ReverseIndex = Result<BTreeMap<Vec<u8>, Result<u32, String>>, String>;

pub struct LexicalNames<'a> {
    table: Lexicon<'a>,
    identity: Option<replay_frame::frame::ViewIdentity>,
    names: OnceLock<ReverseIndex>,
    probes: AtomicUsize,
}

enum Lexicon<'a> {
    Shared(replay_frame::frame::SharedLexical, std::marker::PhantomData<&'a ()>),
}

impl std::fmt::Debug for LexicalNames<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Lexicon::Shared(table, _) = &self.table;
        f.debug_struct("LexicalNames")
            .field("table", table)
            .field("identity", &self.identity)
            .field("names", &self.names)
            .finish()
    }
}

impl Default for LexicalNames<'_> {
    fn default() -> Self {
        Self::new(TableView::Complete(TableRows::LexicalTokens(Vec::new())).into())
    }
}

impl<'a> LexicalNames<'a> {
    pub fn new(table: SharedView) -> Self {
        Self {
            identity: Some(table.identity()),
            table: Lexicon::Shared(table.into(), std::marker::PhantomData),
            names: OnceLock::new(),
            probes: AtomicUsize::new(0),
        }
    }

    pub fn from_source(frame: &dyn replay_frame::frame::RecordedSource) -> Self {
        Self {
            table: Lexicon::Shared(frame.shared_lexical(), std::marker::PhantomData),
            identity: frame.identity(tables::LexicalTokens::ID.index()),
            names: OnceLock::new(),
            probes: AtomicUsize::new(0),
        }
    }

    pub fn from_tables(frame: HourFrame<'a>) -> Self {
        match frame {
            HourFrame::Decoded(decoded) => Self::from_source(decoded),
        }
    }

    fn status(&self) -> OperandStatus<'_> {
        let Lexicon::Shared(table, _) = &self.table;
        table.status()
    }

    pub fn matches(&self, table: &SharedView) -> bool {
        self.identity
            .as_ref()
            .is_some_and(|identity| identity.is(table))
    }

    pub fn token_of(&self, name: &[u8]) -> Result<Option<u32>, String> {
        crate::triggers::inputs::named(tables::LexicalTokens::ID, "literal", name);
        if let Some(names) = self.names.get() {
            return game_base::lexicon::token_of(names.as_ref().map_err(Clone::clone)?, name);
        }
        if self.probes.fetch_add(1, Ordering::Relaxed) < LEXICAL_LINEAR_LIMIT {
            return crate::triggers::inputs::unrecorded(|| {
                if let Some(reason) = unrecorded(self.status()) {
                    return Err(reason);
                }
                let Lexicon::Shared(table, _) = &self.table;
                scan_token_of(
                    table.rows().into_iter().map(|row| Ok((row.token, row.literal.as_slice()))),
                    name,
                )
            });
        }
        let names = self
            .names
            .get_or_init(|| crate::triggers::inputs::unrecorded(|| {
                if let Some(reason) = unrecorded(self.status()) {
                    return Err(reason);
                }
                let Lexicon::Shared(table, _) = &self.table;
                reverse(table.rows().into_iter().map(|row| Ok((row.token, row.literal.as_slice()))))
            }))
            .as_ref()
            .map_err(Clone::clone)?;
        game_base::lexicon::token_of(names, name)
    }
}






















