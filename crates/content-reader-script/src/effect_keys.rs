
use engine_executable::executable_tables::{RuntimeTable, view};
use engine_executable::fixed_tokens::FixedToken;

use crate::{key_names::KeyNames, native::{Field, Kind, Shape}, trigger_keys::ScopeStep};
use content_reader_parser::parser::{Item, c_string};

mod classes;
pub(crate) mod key_readers;
pub use key_readers::{is_own_field, reads_scope_chain};
pub(crate) mod value_readers;
pub(crate) const READ_SCRIPT: u64 = 0x140587F40;
pub(crate) const READ_EFFECT: u64 = 0x140588290;
pub(crate) const READ_VALUE: u64 = 0x141436660;
fn fixed(token: FixedToken) -> Result<u32, &'static str> {
    engine_executable::fixed_tokens::check(token)
}

fn conditional_marker(token: u32) -> bool {
    [FixedToken::ElseEffect, FixedToken::ElseIfEffect]
        .into_iter()
        .any(|marker| fixed(marker) == Ok(token))
}
pub(crate) static REGISTERED_EFFECTS: RuntimeTable<&'static [(u32, &'static str)]> =
    RuntimeTable::new(|| view(|tables| &tables.registries, |table| &table.effects[..]));
pub(crate) static EFFECT_CLASSES: RuntimeTable<&'static [(u32, u64, u64)]> = RuntimeTable::new(|| {
    view(
        |tables| &tables.registries,
        |table| &table.effect_classes[..],
    )
});
static EFFECT_NAME_INDEX: std::sync::Mutex<Vec<EffectNameIndex>> = std::sync::Mutex::new(Vec::new());
thread_local! {
    static LOCAL_EFFECT_NAME_INDEX: std::cell::RefCell<Option<EffectNameIndex>> = const { std::cell::RefCell::new(None) };
}

struct EffectNameIndex {
    ptr: usize,
    len: usize,
    map: std::sync::Arc<std::collections::HashMap<Box<[u8]>, u32>>,
}

pub fn registered(keyword: &[u8]) -> Result<Option<u32>, String> {
    let table = *crate::registry_view(&REGISTERED_EFFECTS)?;
    let (ptr, len) = (table.as_ptr() as usize, table.len());
    let map = LOCAL_EFFECT_NAME_INDEX.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(held) = slot.as_ref()
            && held.ptr == ptr
            && held.len == len
        {
            return std::sync::Arc::clone(&held.map);
        }
        let found = {
            let mut guard = EFFECT_NAME_INDEX.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(held) = guard.iter().find(|e| e.ptr == ptr && e.len == len) {
                std::sync::Arc::clone(&held.map)
            } else {
                let mut map = std::collections::HashMap::with_capacity(table.len());
                for &(token, name) in table {
                    map.entry(name.as_bytes().to_ascii_lowercase().into_boxed_slice())
                        .or_insert(token);
                }
                let map = std::sync::Arc::new(map);
                guard.push(EffectNameIndex {
                    ptr,
                    len,
                    map: std::sync::Arc::clone(&map),
                });
                map
            }
        };
        *slot = Some(EffectNameIndex {
            ptr,
            len,
            map: std::sync::Arc::clone(&found),
        });
        found
    });
    Ok(if keyword.len() <= 64 {
        let mut buf = [0u8; 64];
        for (dst, &src) in buf[..keyword.len()].iter_mut().zip(keyword) {
            *dst = src.to_ascii_lowercase();
        }
        map.get(&buf[..keyword.len()]).copied()
    } else {
        map.get(keyword.to_ascii_lowercase().as_slice()).copied()
    })
}
pub fn class(token: u32) -> Result<Option<(u64, u64)>, String> {
    let classes = *crate::registry_view(&EFFECT_CLASSES)?;
    Ok(classes
        .binary_search_by_key(&token, |(id, _, _)| *id)
        .ok()
        .map(|index| (classes[index].1, classes[index].2)))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeClass {
    pub name: &'static str,
    pub vtable: u64,
}
fn class_identity(token: u32) -> Result<Option<(&'static str, u64)>, String> {
    let identities = *crate::registry_view(&classes::CLASS_IDENTITIES)?;
    Ok(identities
        .binary_search_by_key(&token, |&(id, _, _)| id)
        .ok()
        .map(|index| (identities[index].1, identities[index].2)))
}

pub(crate) fn class_vtable(token: u32) -> Result<Option<u64>, String> {
    class_identity(token).map(|found| found.map(|(_, vtable)| vtable))
}

pub fn native_class(keyword: &[u8]) -> Result<Option<NativeClass>, String> {
    let token = if keyword.eq_ignore_ascii_case(b"else") || keyword.eq_ignore_ascii_case(b"else_if")
    {
        fixed(FixedToken::ConditionalEffect).map_err(str::to_owned)?
    } else {
        match registered(keyword)? {
            Some(token) => token,
            None => return Ok(None),
        }
    };
    class_identity(token).map(|found| found.map(|(name, vtable)| NativeClass { name, vtable }))
}
pub fn read_body(bytes: &[u8], names: &KeyNames) -> Result<Vec<Item>, String> {
    let read = crate::native::read(
        bytes,
        crate::native::Mode::KeepMark,
        crate::native::Top::Persistent(()),
        Some(names),
        &mut |(), field| shape(Some(names), field),
    );
    if let Some(why) = read.unsettled {
        return Err(why.to_string());
    }
    if !read.misreads.is_empty() {
        return Err(read
            .misreads
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; "));
    }
    Ok(read.items)
}
pub fn adds_child(item: &Item, names: &KeyNames) -> Result<bool, String> {
    let keyword = item.keyword().map(|keyword| keyword.folded());
    if matches!(keyword.as_deref(), Some(b"else" | b"else_if")) {
        return Ok(false);
    }
    if let Some(keyword) = keyword.as_deref()
        && registered(keyword)?.is_some()
    {
        return Ok(true);
    }
    let key = c_string(item.key.as_deref().unwrap_or_default());
    if item.value.items().is_some() {
        match names.scope(key, item.key_quoted) {
            ScopeStep::Scope(_) => return Ok(true),
            ScopeStep::NotScope => {}
            ScopeStep::Unknown(why) => return Err(why),
        }
    }
    Ok(names.scripted_effects.contains(&key.to_ascii_lowercase()))
}
pub fn description_fields(item: &Item) -> Result<Vec<Item>, String> {
    let items = item.value.items().unwrap_or_default();
    let token = if item.keyword_is("else") {
        Some(fixed(FixedToken::ElseEffect)?)
    } else if item.keyword_is("else_if") {
        Some(fixed(FixedToken::ElseIfEffect)?)
    } else {
        match item.keyword() {
            Some(key) => registered(&key.folded())?,
            None => None,
        }
    };
    let Some(token) = token else {
        return Ok(items.to_vec());
    };
    let class_token = if conditional_marker(token) {
        fixed(FixedToken::ConditionalEffect)?
    } else {
        token
    };
    let (value, key) = class(class_token)?.ok_or_else(|| {
        format!("effect token {class_token} has no class reader in the recorded effect registry")
    })?;
    if value == READ_SCRIPT || value == 0x14056F280 {
        if key == READ_EFFECT && value == READ_SCRIPT {
            return Ok(items.to_vec());
        }
        return key_readers::description_fields(token, items);
    }
    if value == READ_VALUE || items.is_empty() {
        return Ok(Vec::new());
    }
    value_readers::description_fields(value, key, token, item)
}
pub fn random_list_members(item: &Item) -> Result<Vec<Item>, String> {
    let token = match item.keyword() {
        Some(key) => registered(&key.folded())?,
        None => None,
    }
    .ok_or_else(|| "random-list own-key projection needs a registered class".to_string())?;
    key_readers::random_list_members(token, item.value.items().unwrap_or_default())
}
pub fn random_member_fields(item: &Item) -> Vec<Item> {
    key_readers::random_member_fields(item.value.items().unwrap_or_default())
}
pub fn bound_localization_shape(field: &Field<'_>) -> Shape<()> {
    if field.opens() {
        Shape::EffectValueKeys(0x142426550)
    } else {
        Shape::One
    }
}

pub(crate) fn body_error(key: &str, value: &str) -> String {
    format!(
        "field {key} is {value} where the effect reader requires a block: it is reported and nothing more is read"
    )
}

fn class_shape(readers: (u64, u64), field: &Field<'_>) -> Shape<()> {
    let (value_reader, key_reader) = readers;
    if let Some(shape) = key_readers::value_shape(value_reader, field) {
        return shape;
    }
    match readers {
        (READ_SCRIPT, key_reader) => key_readers::shape(key_reader, field),
        (READ_VALUE, _) => Shape::One,
        _ => {
            if let Some(read) = value_readers::shape(value_reader, key_reader, field) {
                return read;
            }
            let name = field.keyword().unwrap_or_default();
            Shape::Reported {
                kind: content_reader_parser::DiagnosticKind::Unsupported,
                report: format!(
                    "Deferred effect `{}`: its value reader is unsupported; by-key reading retained",
                    String::from_utf8_lossy(&name)
                ),
                read: Box::new(Shape::ByKey),
            }
        }
    }
}
pub fn shape(names: Option<&KeyNames>, field: &Field<'_>) -> Shape<()> {
    shaped(names, field).unwrap_or_else(|withheld| Shape::Reported {
        kind: content_reader_parser::DiagnosticKind::Refused,
        report: format!("an effect is read without its effect readers, so what it does is not known: {withheld}"),
        read: Box::new(crate::native::untraced(field)),
    })
}

pub fn shaped(names: Option<&KeyNames>, field: &Field<'_>) -> Result<Shape<()>, String> {
    let keyword = field.keyword();
    if matches!(keyword.as_deref(), Some(b"else" | b"else_if")) {
        let token = match fixed(FixedToken::ConditionalEffect) {
            Ok(token) => token,
            Err(why) => return Ok(Shape::Unsettled(why.to_owned())),
        };
        return Ok(match class(token)? {
            Some(readers) => class_shape(readers, field),
            None => Shape::Unsettled(format!(
                "the conditional effect {token} has no class reader in the recorded effect registry"
            )),
        });
    }
    if let Some(keyword) = keyword.as_deref()
        && let Some(token) = registered(keyword)?
        && let Some(readers) = class(token)?
    {
        return Ok(class_shape(readers, field));
    }
    let Some(names) = names else {
        return Ok(Shape::Unsettled(
            "Effect parsing has no content names for its scope and scripted-effect lookups".into(),
        ));
    };
    if field.opens() {
        match names.scope(c_string(&field.key.text), field.key.kind == Kind::Quoted) {
            ScopeStep::Scope(_) => return Ok(Shape::Effect),
            ScopeStep::NotScope => {}
            ScopeStep::Unknown(why) => return Ok(Shape::Unsettled(why)),
        }
    }
    if names
        .scripted_effects
        .contains(&c_string(&field.key.text).to_ascii_lowercase())
    {
        return Ok(Shape::One);
    }
    Ok(Shape::Skip)
}



#[cfg(feature = "test-support")]
pub(crate) fn synthetic_vocabulary(game: engine_executable::fixture::Executable) -> engine_executable::fixture::Executable {
    let mut game = game;
    for (index, &(name, keys, class)) in key_readers::SYNTHETIC_EFFECTS.iter().enumerate() {
        let class = match (name, class) {
            ("add_unit_bonus", _) => engine_executable::executable_tables::effect_identity::UNIT_STAT_BONUS,
            (_, 0) => 0x2_0000_0000 + index as u64 * 0x10,
            _ => class,
        };
        let value = key_readers::SYNTHETIC_VALUES
            .iter()
            .find(|&&(kept, _)| kept == name)
            .map_or(READ_SCRIPT, |&(_, value)| value);
        if value_readers::SYNTHETIC_EFFECTS.iter().any(|&(kept, _, _)| kept == name) {
            continue;
        }
        let token = key_readers::SYNTHETIC_TOKENS
            .iter()
            .find(|&&(kept, _)| kept == name)
            .map(|&(_, token)| token)
            .or((name == "if").then_some(FixedToken::ConditionalEffect.id()));
        game = match token {
            Some(token) => game.effect_at(token, name, value, keys, class),
            None => game.effect(name, value, keys, class),
        };
    }
    for (index, &(name, value, keys)) in value_readers::SYNTHETIC_EFFECTS.iter().enumerate() {
        let class = match name {
            "country_event" => engine_executable::executable_tables::effect_identity::ANNOUNCE_EVENT,
            "custom_effect_tooltip" => engine_executable::executable_tables::effect_identity::WRITTEN_TOOLTIP,
            "operative_leader_event" => engine_executable::executable_tables::effect_identity::AGENT_EVENT,
            "remove_unit_leader_role" => engine_executable::executable_tables::effect_identity::REMOVE_COMMANDER_ROLE,
            _ => 0x3_0000_0000 + index as u64 * 0x10,
        };
        game = game.effect(name, value, keys, class);
    }
    for (name, class) in [("hidden_effect", 0x142A31D78), ("effect_tooltip", 0x142A31E48)] {
        game = game.effect(name, READ_SCRIPT, READ_EFFECT, class);
    }
    for (index, name) in [
        "add_political_power",
        "add_stability",
        "add_war_support",
        "add_manpower",
        "add_core_of",
        "transfer_state_to",
        "inherit_technology",
        "set_faction_research_unlocked",
    ]
    .into_iter()
    .enumerate()
    {
        let class = match name {
            "add_political_power" => 0x1427E5B28,
            "add_stability" => 0x1427EC728,
            _ => 0x5_0000_0000 + index as u64 * 0x10,
        };
        game = game.effect(name, READ_VALUE, 0, class);
    }
    for (index, name) in ["free_operative", "ai_message"].into_iter().enumerate() {
        let unsupported = 0x6_0000_0000 + index as u64 * 0x10;
        game = game.effect(name, unsupported, 0, unsupported);
    }
    game
}
