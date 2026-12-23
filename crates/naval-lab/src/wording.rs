use crate::formats::MODIFIERS;
use content_reader_key_names::equipment::{StatGroup, StatValue};
use content_reader_layers::ResolvedLayers;
use content_reader_localisation::localisation::{self, Argument, Localisation, View};
use content_reader_parser::parser::Item;
use content_reader_script::equipment_stats::{stat_index, stat_metadata};
use content_reader_script::modifiers::{Modifiers, TargetedModifier};
use game_base::modifiers::{BOOLEAN, NEUTRAL, PERCENT_TIMES_HUNDRED, Shown, Tone, shown};
use game_naval::factors::{Factor, Factors};
use game_naval::ship::Stat;
use naval_loadout::units::{StatList, flat, stats_in};
use naval_setup::SCALE;
use naval_setup::catalogue::{Line, Named};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;

pub(crate) const LANGUAGE: &str = "english";

pub(crate) struct Wording {
    english: Localisation,
}

fn good(tone: Tone) -> Option<bool> {
    match tone {
        Tone::Good => Some(true),
        Tone::Bad => Some(false),
        Tone::Neutral => None,
    }
}

pub(crate) fn lower(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_ascii_lowercase()
}

fn readable(key: &str) -> String {
    let words = key.split('_').filter(|word| !word.is_empty()).map(|word| {
        let mut letters = word.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>()).unwrap_or_default()
    });
    words.collect::<Vec<_>>().join(" ")
}

fn exact(text: String, value: i64) -> String {
    let value = if text.contains('%') { value.saturating_mul(100) } else { value };
    let digits = text.trim_matches(|held: char| !held.is_ascii_digit());
    let kept = digits.parse::<f64>().is_ok_and(|held| (held * SCALE as f64).round() as i64 == value.abs());
    let text = if kept || digits.is_empty() {
        text
    } else {
        text.replacen(digits, &game_base::fixed5::fixed5_to_string(value.abs(), -1), 1)
    };
    if value > 0 && !text.starts_with('+') { format!("+{text}") } else { text }
}

impl Wording {
    pub fn shared(layers: &ResolvedLayers) -> io::Result<Arc<Self>> {
        layers.retained_product("naval lab wording", 1, LANGUAGE.as_bytes(), |layers| {
            Ok(Self { english: localisation::read(layers, LANGUAGE)? })
        })
    }

    fn filled(&self, key: &str, arguments: &[(&str, Argument<'_>)]) -> Option<String> {
        self.english.get(key)?;
        let text = localisation::localised_with(&self.english, key, arguments, View::Plain).ok()?;
        let text = text.trim().trim_end_matches(':').trim_end();
        (!text.is_empty() && !text.contains('[')).then(|| text.to_owned())
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.filled(key, &[])
    }

    pub fn first<'a>(&self, keys: impl IntoIterator<Item = &'a str>) -> Option<String> {
        keys.into_iter().find_map(|key| self.text(key))
    }

    pub fn name(&self, key: &str) -> String {
        self.text(key).unwrap_or_else(|| key.to_owned())
    }

    pub fn named(&self, key: &str, name: Option<String>, detail: Vec<Line>, icon: Option<String>) -> Named {
        Named { key: key.to_owned(), name: name.or_else(|| self.text(key)).unwrap_or_else(|| readable(key)), detail, icon }
    }

    pub fn modifier(&self, name: &str, value: i64) -> Option<Line> {
        let known = MODIFIERS.binary_search_by(|(held, ..)| (*held).cmp(name)).ok().map(|at| MODIFIERS[at]);
        let engine = Factors::named(name).is_some();
        let (key, flags, precision) = match known {
            Some((_, key, flags, precision)) => (key.to_owned(), flags, precision),
            None if engine => (format!("MODIFIER_{}", name.to_ascii_uppercase()), PERCENT_TIMES_HUNDRED | NEUTRAL, 2),
            None => return None,
        };
        if value == 0 && flags & BOOLEAN == 0 {
            return None;
        }
        let (value, tone) = match shown(flags, precision, precision, value, true, false) {
            Shown::Number { text, tone } => (text, tone),
            Shown::YesNo { yes, tone } => (self.name(if yes { "YES" } else { "NO" }), tone),
        };
        Some(Line { label: self.text(&key).unwrap_or_else(|| readable(name)), value, good: good(tone) })
    }

    pub fn labels(&self) -> BTreeMap<String, String> {
        let factors = Factor::ALL.iter().map(|factor| {
            let key = MODIFIERS.binary_search_by(|(held, ..)| (*held).cmp(factor.name())).ok().map(|at| MODIFIERS[at].1);
            (factor.name(), key.and_then(|key| self.text(key)))
        });
        let stats = Stat::ALL.into_iter().map(|(_, name)| {
            let label = stat_metadata().ok().and_then(|stats| stats.iter().find(|(held, ..)| *held == name));
            (name, label.and_then(|(_, label, _)| self.text(label)))
        });
        factors.chain(stats).map(|(name, text)| (name.to_owned(), text.unwrap_or_else(|| readable(name)))).collect()
    }

    pub fn modifiers(&self, modifiers: &Modifiers) -> Vec<Line> {
        let children = modifiers.children.iter().flat_map(|child| self.modifiers(child));
        modifiers.listed().filter_map(|held| self.modifier(&held.name, held.value)).chain(children).collect()
    }

    pub fn against(&self, targeted: &TargetedModifier) -> Vec<Line> {
        let country = targeted.tag.as_deref().filter(|tag| !tag.contains('.')).and_then(|tag| self.text(tag));
        let named = |line: Line| match &country {
            Some(country) => Line { label: format!("{country}: {}", line.label), ..line },
            None => line,
        };
        self.modifiers(&targeted.modifiers).into_iter().map(named).collect()
    }

    pub fn percent(&self, label: &str, value: i64) -> Line {
        let tone = if value > 0 { Some(true) } else { (value < 0).then_some(false) };
        Line { label: label.to_owned(), value: self.share(value, true), good: tone }
    }

    fn share(&self, value: i64, positive: bool) -> String {
        let key = if positive { "STAT_VALUE_CHANGE_PERC" } else { "STAT_VALUE_CHANGE_PERC_NEG" };
        let text = self.filled(key, &[("VALUE", Argument::Fixed5(value))]);
        exact(text.unwrap_or_else(|| game_base::fixed5::fixed5_percent(value, 1, true)), value)
    }

    fn change(&self, label: &str, value: i64) -> String {
        let said = |ending: &str| self.filled(&format!("{label}_{ending}"), &[("VALUE", Argument::Fixed5(value))]);
        let (change, whole) = (said("DIFF"), said("VALUE"));
        let percent = |text: &String| text.contains('%');
        let text = change.clone().filter(percent).or_else(|| whole.filter(percent)).or(change);
        exact(text.unwrap_or_else(|| game_base::fixed5::fixed5_to_string(value, 2)), value)
    }

    pub fn stat(&self, index: usize, value: i64, percent: bool) -> Option<Line> {
        let &(name, label, positive) = stat_metadata().ok()?.get(index)?;
        (value != 0).then(|| Line {
            label: self.text(label).unwrap_or_else(|| readable(name)),
            value: if percent { self.share(value, positive) } else { self.change(label, value) },
            good: Some((value > 0) == positive),
        })
    }

    pub fn stats(&self, group: &StatGroup) -> Vec<Line> {
        let terms = [(&group.add, false), (&group.average, false), (&group.multiply, true)];
        let indices: BTreeSet<usize> = terms.iter().flat_map(|(terms, _)| terms.iter()).map(|term| term.index).collect();
        let held = |terms: &[StatValue], index: usize| terms.iter().find(|term| term.index == index).map(|term| term.value);
        indices
            .into_iter()
            .filter_map(|index| {
                let parts: Vec<Line> = terms
                    .iter()
                    .filter_map(|(terms, percent)| self.stat(index, held(terms, index)?, *percent))
                    .collect();
                let value = parts.iter().map(|part| part.value.as_str()).collect::<Vec<_>>().join(", ");
                let good = parts.first()?.good.filter(|&good| parts.iter().all(|part| part.good == Some(good)));
                Some(Line { label: parts.first()?.label.clone(), value, good })
            })
            .collect()
    }

    pub fn bonus(&self, name: &str, value: i64) -> Option<Line> {
        self.stat(stat_index(name.as_bytes()).ok()??, value, true)
    }

    pub fn penalties(&self, stats: &StatList) -> Vec<Line> {
        stats.iter().filter_map(|(&index, &value)| self.stat(index, value.max(-SCALE), true)).collect()
    }

    pub fn units(&self, blocks: &[Item], naval: &BTreeSet<String>) -> Vec<Line> {
        let mut lines = Vec::new();
        for block in blocks {
            let (Some(key), Some(items)) = (block.keyword().map(|key| lower(&key.folded())), block.value.items()) else { continue };
            if !naval.contains(&key) {
                continue;
            }
            let who = self.name(&key);
            for (index, value) in stats_in(items).unwrap_or_default() {
                if let Some(line) = self.stat(index, value, !flat(index)) {
                    lines.push(Line { label: format!("{who}: {}", line.label), ..line });
                }
            }
        }
        lines
    }
}
