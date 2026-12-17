pub use engine_reference_values::fixed_tokens::FixedToken;

use crate::executable_tables;

pub fn check(token: FixedToken) -> Result<u32, &'static str> {
    let tables = executable_tables::current().ok_or(token.unproven())?;
    let keywords = tables.keywords.as_ref().map_err(|_| token.unproven())?;
    if keywords.proves(token) { Ok(token.id()) } else { Err(token.mismatch()) }
}

pub fn of(id: u32) -> Result<Option<FixedToken>, &'static str> {
    FixedToken::row(id).map(|token| check(token).map(|_| token)).transpose()
}
