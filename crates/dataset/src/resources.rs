use std::collections::{BTreeMap, HashSet};

use replay_data::rows::TableId;
use widget_data::model::Paint;
use widget_data::{Art, Text, TextValue};

use crate::art;
use crate::fold::{self, In};
use crate::names::Names;
use crate::rows::reason;

pub const RESOURCE_NAME_NOT_RECORDED: &str = "Resource Name Not Recorded";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedResource {
    pub id: u32,
    pub token: Option<String>,
    pub ordinal: u32,
    pub name: TextValue,
}

impl ResolvedResource {
    pub fn column_key(&self, prefix: &str) -> String {
        match &self.token {
            Some(tok) if self.ordinal > 1 => format!("{prefix}{tok}#{}", self.ordinal),
            Some(tok) => format!("{prefix}{tok}"),
            None => format!("{prefix}resource:{}", self.id),
        }
    }

    pub fn column_label(&self) -> String {
        match self.name.text() {
            Some(text) => text.as_str().to_owned(),
            None if self.ordinal > 1 => format!("{RESOURCE_NAME_NOT_RECORDED} ({})", self.ordinal),
            None => RESOURCE_NAME_NOT_RECORDED.to_owned(),
        }
    }

    pub fn art(&self) -> Option<Art> {
        let tok = self.token.as_deref()?;
        Some(art::resource(tok, self.ordinal, tok))
    }

    pub fn paint(&self) -> Paint {
        Paint::Series(u8::try_from(self.id % 256).unwrap_or(0))
    }
}

pub fn unresolved_resource(id: u32, why: &str) -> ResolvedResource {
    ResolvedResource { id, token: None, ordinal: 1, name: TextValue::NotRecorded(reason(why)) }
}

fn with_ordinal(name: TextValue, ordinal: u32) -> TextValue {
    if ordinal <= 1 {
        return name;
    }
    match name {
        TextValue::Known(text) => TextValue::Known(Text::new(format!("{} ({ordinal})", text.as_str())).unwrap_or(text)),
        TextValue::Partial { text, reason, bound } => TextValue::Partial { text: Text::new(format!("{} ({ordinal})", text.as_str())).unwrap_or(text), reason, bound },
        other => other,
    }
}

pub struct ResourceDefs {
    token_col: usize,
    literal_col: usize,
    defs: BTreeMap<u32, Option<u32>>,
    watched_tokens: HashSet<u32>,
    defs_complete: bool,
    defs_refusal: Option<String>,
    tokens_complete: bool,
    tokens_refusal: Option<String>,
}

impl Default for ResourceDefs {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourceDefs {
    pub fn new() -> Self {
        Self {
            token_col: fold::column(TableId::ResourceDefinitions, "token"),
            literal_col: fold::column(TableId::LexicalTokens, "literal"),
            defs: BTreeMap::new(),
            watched_tokens: HashSet::new(),
            defs_complete: false,
            defs_refusal: None,
            tokens_complete: false,
            tokens_refusal: None,
        }
    }

    pub fn forget(&mut self) {
        self.defs.clear();
        self.watched_tokens.clear();
        self.defs_complete = false;
        self.defs_refusal = None;
        self.tokens_complete = false;
        self.tokens_refusal = None;
    }

    pub fn contains(&self, id: u32) -> bool {
        self.defs_complete && self.defs.contains_key(&id)
    }

    pub fn update(&mut self, defs_in: &In<'_>, tokens_in: &In<'_>) -> bool {
        let defs_changed = self.update_defs(defs_in);
        let tokens_changed = self.update_tokens(tokens_in);
        defs_changed || tokens_changed
    }

    fn update_defs(&mut self, defs_in: &In<'_>) -> bool {
        if !defs_in.complete() {
            let why = defs_in.refusal(TableId::ResourceDefinitions);
            let changed = self.defs_complete || self.defs_refusal.as_deref() != Some(why.as_str());
            self.defs.clear();
            self.watched_tokens.clear();
            self.defs_complete = false;
            self.defs_refusal = Some(why);
            return changed;
        }
        let read_token = |slot: u32| defs_in.number(self.token_col, slot).and_then(|v| u32::try_from(v).ok());
        if defs_in.whole || !self.defs_complete {
            self.defs.clear();
            for (slot, key) in defs_in.rows() {
                self.defs.insert(key as u32, read_token(slot));
            }
            self.watched_tokens = self.defs.values().flatten().copied().collect();
            self.defs_complete = true;
            self.defs_refusal = None;
            return true;
        }
        if defs_in.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in defs_in.deleted() {
            changed |= self.defs.remove(&(key as u32)).is_some();
        }
        for (slot, key) in defs_in.touched() {
            let token = read_token(slot);
            changed |= self.defs.insert(key as u32, token) != Some(token);
        }
        if changed {
            self.watched_tokens = self.defs.values().flatten().copied().collect();
        }
        changed
    }

    fn update_tokens(&mut self, tokens_in: &In<'_>) -> bool {
        if !tokens_in.complete() {
            let why = tokens_in.refusal(TableId::LexicalTokens);
            let changed = self.tokens_complete || self.tokens_refusal.as_deref() != Some(why.as_str());
            self.tokens_complete = false;
            self.tokens_refusal = Some(why);
            return changed;
        }
        let was_incomplete = !self.tokens_complete;
        self.tokens_complete = true;
        self.tokens_refusal = None;
        if was_incomplete || tokens_in.whole || tokens_in.moved || tokens_in.rewitnessed() {
            return true;
        }
        if tokens_in.quiet() {
            return false;
        }
        tokens_in
            .deleted()
            .iter()
            .map(|&(_, key)| key as u32)
            .chain(tokens_in.touched().into_iter().map(|(_, key)| key as u32))
            .any(|token| self.watched_tokens.contains(&token))
    }

    fn spell(&self, tokens_in: &In<'_>, token: u32) -> Option<String> {
        if !self.tokens_complete {
            return None;
        }
        let slot = tokens_in.find(u128::from(token)).filter(|&s| tokens_in.witnessed(s))?;
        let bytes = tokens_in.text(self.literal_col, slot)?;
        let text = std::str::from_utf8(bytes).ok()?;
        (!text.is_empty()).then(|| text.to_owned())
    }

    pub fn resolved(&self, tokens_in: &In<'_>, names: &Names) -> BTreeMap<u32, ResolvedResource> {
        let mut out = BTreeMap::new();
        if !self.defs_complete {
            return out;
        }
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        for (&id, &token) in &self.defs {
            let spelled = token.and_then(|t| self.spell(tokens_in, t));
            let entry = match spelled {
                Some(tok) => {
                    let count = seen.entry(tok.clone()).or_default();
                    *count += 1;
                    let ordinal = *count;
                    let name = with_ordinal(names.text(&game_model::resources::name_key(&tok)), ordinal);
                    ResolvedResource { id, token: Some(tok), ordinal, name }
                }
                None => {
                    let why = match self.tokens_refusal.as_deref() {
                        Some(refusal) => format!("Resource {id}: its spelling was not recorded at this hour ({refusal})"),
                        None => format!("Resource {id} has no recorded spelling at this hour"),
                    };
                    unresolved_resource(id, &why)
                }
            };
            out.insert(id, entry);
        }
        out
    }

    pub fn missing_reason(&self, id: u32) -> String {
        match self.defs_refusal.as_deref() {
            Some(refusal) => format!("Resource {id}: resource definitions were not recorded at this hour ({refusal})"),
            None => format!("Resource {id} has no recorded definition at this hour"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_resource_formats_unique_duplicate_and_unresolved_keys_and_art() {
        let first = ResolvedResource { id: 0, token: Some("zz_ore".to_owned()), ordinal: 1, name: TextValue::Known(Text::new("Zed Ore").unwrap()) };
        assert_eq!(first.column_key("r:"), "r:zz_ore");
        assert_eq!(first.column_label(), "Zed Ore");
        assert_eq!(first.art().map(|a| a.handle.to_string()).as_deref(), Some("resource/1/1/zz_ore"));

        let second = ResolvedResource { id: 2, token: Some("zz_ore".to_owned()), ordinal: 2, name: with_ordinal(TextValue::Known(Text::new("Zed Ore").unwrap()), 2) };
        assert_eq!(second.column_key("r:"), "r:zz_ore#2");
        assert_eq!(second.column_label(), "Zed Ore (2)");
        assert_eq!(second.art().map(|a| a.handle.to_string()).as_deref(), Some("resource/1/2/zz_ore"));

        let missing = unresolved_resource(7, "not recorded");
        assert_eq!(missing.column_key("r:"), "r:resource:7");
        assert_eq!(missing.column_label(), RESOURCE_NAME_NOT_RECORDED, "a resource with no recorded spelling is named as such, never by its internal id");
        assert_eq!(missing.art(), None);
        assert!(ResourceDefs::new().missing_reason(7).contains("Resource 7"), "the id stays in the reason, for details");

        let elided = ResolvedResource {
            id: 3,
            token: Some("zz_ore".to_owned()),
            ordinal: 1,
            name: TextValue::Partial { text: Text::new("PRODUCTION_MATERIALS_ZZ_ORE").unwrap(), reason: reason("bad format"), bound: widget_data::Bound::Partial },
        };
        assert_eq!(elided.column_label(), "PRODUCTION_MATERIALS_ZZ_ORE", "a name the localisation could not fully format keeps its own text, never the bare token");
        let unnamed = ResolvedResource { id: 4, token: Some("zz_ore".to_owned()), ordinal: 2, name: TextValue::NotRecorded(reason("not recorded")) };
        assert_eq!(unnamed.column_label(), format!("{RESOURCE_NAME_NOT_RECORDED} (2)"), "an unrecorded name never falls back to the token");
    }
}
