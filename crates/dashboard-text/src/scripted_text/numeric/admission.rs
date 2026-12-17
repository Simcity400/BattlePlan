
use super::*;
use engine_executable::{
    executable_tables::numeric::NumericIdentity, executable_tables::numeric::NumericProperty,
    executable_tables::numeric::NumericScope, executable_tables::numeric::NumericTables,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PropertyHandler {
    Country,
    State,
    UnitLeader,
    Character,
    Balance,
    Callback,
}

fn property_handler(property: &NumericProperty) -> Result<PropertyHandler, String> {
    Ok(match property.identity {
        NumericIdentity::Scope {
            scope: NumericScope::Country,
            ordinal: ordinal @ 46..=58,
            ..
        } => {
            if !balance::matches_numeric_handler(property.name, ordinal) {
                return Err(format!(
                    "{}: numeric balance property has no matching implemented handler",
                    property.name
                ));
            }
            PropertyHandler::Balance
        }
        NumericIdentity::Scope {
            scope: NumericScope::Country,
            ..
        } => PropertyHandler::Country,
        NumericIdentity::Scope {
            scope: NumericScope::State,
            ..
        } => PropertyHandler::State,
        NumericIdentity::Scope {
            scope: NumericScope::UnitLeader,
            ..
        } => PropertyHandler::UnitLeader,
        NumericIdentity::Scope {
            scope: NumericScope::Character,
            ..
        } => PropertyHandler::Character,
        NumericIdentity::Callback { .. } => PropertyHandler::Callback,
    })
}

pub(super) fn property(name: &str) -> Result<bool, String> {
    let numeric = engine_executable::executable_tables::numeric().map_err(|error| error.to_string())?;
    Ok(numeric.exact(name).map(property_handler).transpose()?.is_some_and(|handler| handler != PropertyHandler::Callback))
}

fn registered_property(tables: &NumericTables, name: &str) -> Result<bool, String> {
    tables
        .exact(name)
        .map(property_handler)
        .transpose()
        .map(|handler| handler.is_some())
}

pub(super) fn admit<'a>(
    text: &ScriptedText<'a>,
    operand: &str,
    scopes: &ExpansionScopes<'_, 'a>,
    start: usize,
) -> Result<(), String> {
    if let Some((_, suffix)) = operand.rsplit_once('.') {
        let numeric =
            engine_executable::executable_tables::numeric().map_err(|error| error.to_string())?;
        let names = text
            .content
            .names()
            .map_err(|why| format!("{suffix}: {why}"))?;
        if registered_property(numeric, suffix)?
            || names.contains_key(suffix.as_bytes())
        {
            return Err(format!(
                "{suffix}: numeric localisation's property dispatch is not reproduced"
            ));
        }
        if !names.unknown.is_empty() {
            return Err(format!(
                "{suffix}: whether numeric localisation selects a scripted property is unknown: {}",
                names.unknown.join("; ")
            ));
        }
    }
    let evaluator = scopes.evaluator(text, crate::triggers::Temps::Stale)?;
    let parsed = evaluator
        .operand(operand.as_bytes())
        .map_err(|why| why.to_string())?;
    if parsed.literal.is_some()
        || parsed.token.is_some()
        || parsed.mtth.is_some()
        || parsed.mio.is_some()
        || parsed.special_project.is_some()
        || parsed.unset.is_some()
    {
        return Ok(());
    }
    let original = operand
        .strip_prefix("var:")
        .or_else(|| operand.strip_prefix("temp_var:"))
        .unwrap_or(operand);
    let mut remainder = original;
    for delimiter in ['?', '^'] {
        if let Some(at) = remainder.find(delimiter).filter(|at| *at > 0) {
            remainder = &remainder[..at];
        }
    }
    if let Some(at) = remainder.find('@') {
        remainder = &remainder[..at];
    }
    if let Some((_, rest)) = remainder.split_once(':') {
        remainder = rest;
    }
    let mut parts = remainder.split('.');
    let candidate = parts.next().unwrap_or_default();
    let second = parts.next();
    if parts.next().is_some()
        || candidate.is_empty()
        || (second.is_none() && (parsed.random || parsed.ai_random || parsed.num))
        || (second.is_some()
            && (parsed.country.is_some() || parsed.state.is_some() || parsed.global))
    {
        return Ok(());
    }
    evaluator
        .admit_localisation_parse_character(candidate, entries::entry_scopes(scopes, start, false))
        .map_err(|why| why.to_string())
}
