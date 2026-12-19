
use super::*;
use crate::triggers::{Evaluator, Temps};
use content_reader_scripted_localisation::scripted_localisation::RandomList;

pub use replay_data::event_feed_rows::random::{scope_counter, scope_seed, scoped_draw};
pub(crate) use replay_data::event_feed_rows::random::scoped_word;

fn draw(seed: u32) -> i32 {
    scoped_draw(scope_seed(seed), scope_counter(seed))
}

fn pick(
    count: usize,
    mut weight: impl FnMut(usize) -> Result<i32, String>,
    seed: impl FnOnce() -> Result<u32, String>,
) -> Result<Option<usize>, String> {
    if count == 1 {
        return Ok(Some(0));
    }
    let weights = (0..count).map(&mut weight).collect::<Result<Vec<_>, _>>()?;
    let total = weights
        .iter()
        .fold(0_i32, |sum, weight| sum.wrapping_add(*weight));
    if total <= 0 {
        return Ok(None);
    }
    let mut cursor = draw(seed()?) % total;
    for (index, weight) in weights.into_iter().enumerate() {
        cursor = cursor.wrapping_sub(weight);
        if cursor < 0 {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

impl<'a> ScriptedText<'a> {
    pub(super) fn random_key<'r>(
        &self,
        list: &'r RandomList,
        bound: &ExpansionScopes<'_, 'a>,
        at: usize,
        scopes: crate::triggers::Scopes,
        evaluator: Option<&Evaluator<'_, 'a>>,
        temps: Temps,
    ) -> Result<Option<&'r [u8]>, String> {
        if list.members.len() == 1 {
            return Ok(Some(&list.members[0].key));
        }
        let fallback = if evaluator.is_none()
            && list
                .members
                .iter()
                .any(|member| !member.modifiers.is_empty())
        {
            Some(bound.evaluator(self, temps)?)
        } else {
            None
        };
        let evaluator = evaluator.or(fallback.as_ref());
        let mut seeded = None;
        let index = pick(
            list.members.len(),
            |i| match evaluator {
                Some(evaluator) => evaluator
                    .localisation_weight(&list.members[i], scopes)
                    .map_err(|why| why.to_string()),
                None => Ok(crate::triggers::scripted_localisation::constant_weight(
                    &list.members[i],
                )),
            },
            || {
                if !list
                    .seed
                    .iter()
                    .any(|field| field.value.scalar().is_some_and(|text| !text.is_empty()))
                {
                    return bound.scope(at).require_random_seed();
                }
                let evaluator = match evaluator {
                    Some(evaluator) => evaluator,
                    None => &*seeded.insert(bound.evaluator(self, temps)?),
                };
                match evaluator
                    .localisation_seed(list, scopes)
                    .map_err(|why| why.to_string())?
                {
                    Some(seed) => Ok(seed),
                    None => bound.scope(at).require_random_seed(),
                }
            },
        );
        if let Some(evaluator) = evaluator.or(seeded.as_ref()) {
            bound.session.replace(Some(evaluator.variable_session()));
        }
        let index = index?;
        Ok(index.map(|i| list.members[i].key.as_slice()))
    }
}
