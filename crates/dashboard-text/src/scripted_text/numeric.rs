
use super::*;

mod admission;

pub(super) fn format_variable(expression: &str, value: i64) -> String {
    let format = expression
        .split_once('|')
        .map(|(_, format)| format.as_bytes());
    content_reader_localisation::localisation::format_scripted_variable(value, format)
}

pub(super) enum Numeric {
    Number(i64),
    Text(String),
}

impl<'a> ScriptedText<'a> {
    pub(super) fn numeric(
        &self,
        expression: &str,
        scopes: &ExpansionScopes<'_, 'a>,
        start: usize,
    ) -> Result<Numeric, String> {
        let operand = expression.split_once('|').map_or(expression, |(operand, _)| operand);
        let within = |why: String| format!("[?{expression}]: {why}");
        if let Some((name, age)) = operand.rsplit_once(':').filter(|(_, age)| matches!(*age, "days" | "days_left")) {
            let evaluator = scopes.evaluator(self, crate::triggers::Temps::Stale).map_err(within)?;
            let found = evaluator.flag_age(name.as_bytes(), age == "days_left", entries::entry_scopes(scopes, start, false)).map_err(|why| within(why.to_string()))?;
            return found.map(Numeric::Number).ok_or_else(|| within(format!("the flag {name} is not set on the scope, so the game reads {operand} as a variable, which names no variable")));
        }
        if let Some((prefix, property)) = operand.rsplit_once('.')
            && admission::property(property)?
        {
            return self.dispatched(prefix, property, scopes, start).map(Numeric::Text).map_err(within);
        }
        self.numeric_value(expression, scopes, start).map(Numeric::Number)
    }

    fn dispatched(&self, prefix: &str, property: &str, scopes: &ExpansionScopes<'_, 'a>, start: usize) -> Result<String, String> {
        use crate::triggers::Scope;
        let evaluator = scopes.evaluator(self, crate::triggers::Temps::Stale)?;
        let held = evaluator.scoped_scope(prefix.as_bytes(), entries::entry_scopes(scopes, start, false)).map_err(|why| why.to_string())?;
        scopes.session.replace(Some(evaluator.variable_session()));
        let object = match held {
            Some(Scope::Country(slot) | Scope::CountryLeader { country: slot, .. }) => Object::Country(slot),
            Some(Scope::State(state)) => Object::State(Some(state)),
            Some(Scope::Character(id)) => Object::Character(id),
            Some(other) => return Err(format!("{property} of {other:?}: the game dispatches it on a scope kind this reader does not name")),
            None => match prefix.split('.').next().filter(|head| head.len() == 3).and_then(|tag| self.scopes.country(tag)) {
                Some(slot) => Object::Country(slot),
                None => return Ok(String::new()),
            },
        };
        self.property_of(object, property, scopes)?.ok_or_else(|| format!("{property} is no property of that scope this reader gives"))
    }

    pub(super) fn numeric_value(
        &self,
        expression: &str,
        scopes: &ExpansionScopes<'_, 'a>,
        start: usize,
    ) -> Result<i64, String> {
        let operand = expression
            .split_once('|')
            .map_or(expression, |(operand, _)| operand);
        let normalized;
        let operand = if operand.contains('\u{12}') {
            normalized = operand.replacen('\u{12}', "@", 1);
            normalized.as_str()
        } else {
            operand
        };
        let within = |why| format!("[?{expression}]: {why}");
        admission::admit(self, operand, scopes, start).map_err(within)?;
        let evaluator = scopes
            .evaluator(self, crate::triggers::Temps::Stale)
            .map_err(within)?;
        let value = evaluator.scoped_localisation_value(
            operand.as_bytes(),
            entries::entry_scopes(scopes, start, false),
        );
        scopes.session.replace(Some(evaluator.variable_session()));
        value.map_err(|why| within(why.to_string()))
    }
}
