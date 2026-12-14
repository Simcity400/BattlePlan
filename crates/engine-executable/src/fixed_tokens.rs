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


#[cfg(test)]
mod tests {
    use super::{FixedToken, check, of};
    use crate::executable_tables::{self, synthetic};

    #[test]
    fn a_number_is_proven_only_by_the_keyword_table_in_scope() {
        let unselected = FixedToken::Unselected;
        executable_tables::enter(None);
        assert_eq!(check(unselected), Err(unselected.unproven()));
        let names = vec![(unselected.id(), "synthetic_word")];
        let recorded = synthetic::keyword_table(names.clone(), Vec::new(), false);
        executable_tables::enter(Some(synthetic::Parts::empty().keywords(recorded).assemble()));
        assert_eq!(check(unselected), Err(unselected.mismatch()));
        assert_eq!(of(unselected.id()), Err(unselected.mismatch()));
        assert_eq!(of(1), Ok(None));
        let pinned = synthetic::keyword_table(names, Vec::new(), true);
        executable_tables::enter(Some(synthetic::Parts::empty().keywords(pinned).assemble()));
        assert_eq!(check(unselected), Ok(unselected.id()));
        assert_eq!(of(unselected.id()), Ok(Some(unselected)));
    }
}
