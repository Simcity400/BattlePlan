use std::sync::Arc;

use widget_data::Art;

pub use widget_data::art::FLAG_PREFIX;
pub(crate) const EQUIPMENT_SPRITE_PREFIX: &str = "equipment/1/sprite/";
pub(crate) const EQUIPMENT_PATH_PREFIX: &str = "equipment/1/path/";
pub(crate) const EQUIPMENT_UNRESOLVED_PREFIX: &str = "equipment/1/unresolved/";
pub const UNIT_PREFIX: &str = "unit/1/";
pub(crate) const SPRITE_PREFIX: &str = "sprite/1/";
pub(crate) const FIRST_SPRITE_PREFIX: &str = "first-sprite/1/";
pub(crate) const PORTRAIT_PREFIX: &str = "portrait/1/";
pub(crate) const RESOURCE_PREFIX: &str = "resource/1/";
pub(crate) const TEXT_ICON_PREFIX: &str = "text-icon/1/";
pub(crate) const TEMPLATE_PREFIX: &str = "template/1/";
pub(crate) const STAND_IN_PREFIX: &str = "stand-in/1/";
pub(crate) const BADGE_PREFIX: &str = "badge/1/";
pub(crate) const ALPHA_PREFIX: &str = "alpha/1/";

pub const FALLBACK: &str = "GFX_default_fallback_texture";
pub const IDEA_UNKNOWN: &str = "GFX_idea_unknown";
pub const GOAL_UNKNOWN: &str = "GFX_goal_unknown";
pub const DECISION_UNKNOWN: &str = "GFX_decision_unknown";
pub(crate) const TRAIT_UNKNOWN: &str = "GFX_trait_unknown";
pub(crate) const PORTRAIT_UNKNOWN: &str = "GFX_portrait_unknown";
pub(crate) const UNIT_UNKNOWN: &str = "GFX_unit_category_unknown";
pub const EVENT_UNKNOWN: &str = "GFX_report_event_PLACEHOLDER";

pub(crate) const EQUIPMENT_TYPE_ABSENT_REASON: &str = "No equipment type icon sprite is defined in the recording's content";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EquipmentIcon<'a> {
    Sprite(&'a str),
    Path(&'a str),
    Unresolved(&'a str),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Handle<'a> {
    Flag(Vec<&'a str>),
    Equipment(EquipmentIcon<'a>),
    Unit(&'a str),
    Sprite { name: &'a str, frame: u32 },
    FirstSprite(Vec<&'a str>),
    Portrait { kind: u32, identity: &'a str },
    Resource { token: &'a str, ordinal: u32 },
    TextIcon(&'a str),
    Template { custom: u16, unit: Option<&'a str> },
    Badge { inner: &'a str },
    Alpha { permille: u32, inner: &'a str },
}

pub fn badge(art: &Art) -> Art {
    Art::new(format!("{BADGE_PREFIX}{}", art.handle), art.short.clone())
}

pub fn alpha(permille: u32, art: &Art) -> Art {
    Art::new(format!("{ALPHA_PREFIX}{permille}/{}", art.handle), art.short.clone())
}

pub fn flag<I, S>(candidates: I, short: impl Into<Arc<str>>) -> Art
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut handle = String::from(FLAG_PREFIX);
    for (index, candidate) in candidates.into_iter().enumerate() {
        if index > 0 {
            handle.push(';');
        }
        handle.push_str(candidate.as_ref());
    }
    Art::new(handle, short)
}

pub fn equipment(icon: EquipmentIcon<'_>, short: impl Into<Arc<str>>) -> Art {
    let handle = match icon {
        EquipmentIcon::Sprite(name) => format!("{EQUIPMENT_SPRITE_PREFIX}{name}"),
        EquipmentIcon::Path(path) => format!("{EQUIPMENT_PATH_PREFIX}{path}"),
        EquipmentIcon::Unresolved(reason) => format!("{EQUIPMENT_UNRESOLVED_PREFIX}{reason}"),
    };
    Art::new(handle, short)
}

pub fn equipment_type(
    definitions: &crate::definitions::Definitions,
    archetype: &str,
    tag: Option<&str>,
    short: impl Into<Arc<str>>,
) -> Art {
    match definitions.equipment_type_icon(archetype, tag) {
        Ok(Some(sprite)) => equipment(EquipmentIcon::Sprite(&sprite), short),
        Ok(None) => equipment(EquipmentIcon::Unresolved(EQUIPMENT_TYPE_ABSENT_REASON), short),
        Err(why) => equipment(EquipmentIcon::Unresolved(&why), short),
    }
}

pub fn custom_icon_index(custom: i64) -> Option<u16> {
    u16::try_from(custom as i16).ok()
}

pub fn template_sprite(custom: u16) -> String {
    format!("GFX_div_templ_{custom}_large")
}

pub fn template(custom: u16, unit: Option<&str>, short: impl Into<Arc<str>>) -> Art {
    Art::new(format!("{TEMPLATE_PREFIX}{custom}/{}", unit.unwrap_or_default()), short)
}

pub fn unit(unit: &str, short: impl Into<Arc<str>>) -> Art {
    Art::new(format!("{UNIT_PREFIX}{unit}"), short)
}

pub fn leader_trait(token: &str) -> Art {
    standing_in(TRAIT_UNKNOWN, sprite(&format!("GFX_trait_{token}"), token))
}

pub fn sprite(name: &str, short: impl Into<Arc<str>>) -> Art {
    sprite_frame(name, 0, short)
}

pub fn sprite_frame(name: &str, frame: u32, short: impl Into<Arc<str>>) -> Art {
    Art::new(format!("{SPRITE_PREFIX}{frame}/{name}"), short)
}

pub fn first_sprite(names: &[String], short: impl Into<Arc<str>>) -> Art {
    Art::new(format!("{FIRST_SPRITE_PREFIX}{}", names.join(";")), short)
}

pub fn hull(hull: &str, technology: Option<&str>, tag: Option<&str>, capital: bool, short: impl Into<Arc<str>>) -> Art {
    let suffixes: &[&str] = if capital { &["_capital_medium", "_medium"] } else { &["_medium"] };
    let names: Vec<String> = [Some(hull), technology]
        .into_iter()
        .flatten()
        .flat_map(|name| suffixes.iter().flat_map(move |suffix| tag.map(|tag| format!("GFX_{tag}_{name}{suffix}")).into_iter().chain([format!("GFX_{name}{suffix}")])))
        .collect();
    first_sprite(&names, short)
}

pub fn module(module: &str, gfx: Option<&str>, short: impl Into<Arc<str>>) -> Art {
    let spelt = |name: &str| if name.starts_with("GFX_") { vec![name.to_owned()] } else { vec![format!("GFX_EMI_{name}"), format!("GFX_SMI_{name}")] };
    let names: Vec<String> = [Some(module), gfx].into_iter().flatten().flat_map(spelt).collect();
    first_sprite(&names, short)
}

pub fn portrait(kind: u32, identity: &str, short: impl Into<Arc<str>>) -> Art {
    Art::new(format!("{PORTRAIT_PREFIX}{kind}/{identity}"), short)
}

pub fn resource(token: &str, ordinal: u32, short: impl Into<Arc<str>>) -> Art {
    Art::new(format!("{RESOURCE_PREFIX}{ordinal}/{token}"), short)
}

pub fn text_icon(name: &str, short: impl Into<Arc<str>>) -> Art {
    Art::new(format!("{TEXT_ICON_PREFIX}{name}"), short)
}

pub fn standing_in(stand_in: &str, art: Art) -> Art {
    Art { handle: format!("{STAND_IN_PREFIX}{stand_in}/{}", art.handle).into(), short: art.short }
}

pub fn unknown(placeholder: &str, short: &str, why: &str) -> Art {
    standing_in(placeholder, Art::missing(short, why))
}

pub fn missing_reason(handle: &str) -> Option<&str> {
    stand_in(handle).1.strip_prefix(widget_data::art::MISSING_PREFIX)
}

pub fn stand_in(handle: &str) -> (Option<&str>, &str) {
    handle.strip_prefix(STAND_IN_PREFIX).and_then(|rest| rest.split_once('/')).map_or((None, handle), |(stand_in, inner)| (Some(stand_in), inner))
}

pub fn placeholders(handle: &str) -> Vec<&str> {
    let (stand_in, inner) = stand_in(handle);
    let (kind, drawn) = match parse(inner) {
        Err(_) if missing_reason(handle).is_some() => (None, None),
        Ok(Handle::Flag(_)) | Err(_) => return Vec::new(),
        Ok(Handle::Alpha { inner, .. } | Handle::Badge { inner }) => return placeholders(inner),
        Ok(Handle::Portrait { .. }) => (Some(PORTRAIT_UNKNOWN), None),
        Ok(Handle::Unit(_) | Handle::Template { .. }) => (Some(UNIT_UNKNOWN), None),
        Ok(Handle::Sprite { name, .. }) => (None, Some(name)),
        Ok(Handle::Equipment(_) | Handle::FirstSprite(_) | Handle::Resource { .. } | Handle::TextIcon(_)) => (None, None),
    };
    stand_in.or(kind).into_iter().chain([FALLBACK]).filter(|sprite| Some(*sprite) != drawn).collect()
}

fn non_empty<'a>(handle: &str, kind: &str, text: &'a str) -> Result<&'a str, String> {
    if text.is_empty() || text.contains('\0') {
        return Err(format!("{handle:?} names no valid {kind} art handle"));
    }
    Ok(text)
}

pub fn parse(handle: &str) -> Result<Handle<'_>, String> {
    let (_, handle) = stand_in(handle);
    if let Some(rest) = handle.strip_prefix(FLAG_PREFIX) {
        let candidates: Vec<&str> = rest.split(';').collect();
        if candidates.iter().all(|key| !key.is_empty() && !key.contains('\0')) {
            return Ok(Handle::Flag(candidates));
        }
        return Err(format!("{handle:?} names no recorded flag chain"));
    }
    if let Some(rest) = handle.strip_prefix(EQUIPMENT_SPRITE_PREFIX) {
        return Ok(Handle::Equipment(EquipmentIcon::Sprite(non_empty(handle, "equipment", rest)?)));
    }
    if let Some(rest) = handle.strip_prefix(EQUIPMENT_PATH_PREFIX) {
        return Ok(Handle::Equipment(EquipmentIcon::Path(non_empty(handle, "equipment", rest)?)));
    }
    if let Some(rest) = handle.strip_prefix(EQUIPMENT_UNRESOLVED_PREFIX) {
        return Ok(Handle::Equipment(EquipmentIcon::Unresolved(non_empty(handle, "equipment", rest)?)));
    }
    if let Some(rest) = handle.strip_prefix(UNIT_PREFIX) {
        return Ok(Handle::Unit(non_empty(handle, "unit", rest)?));
    }
    if let Some(rest) = handle.strip_prefix(SPRITE_PREFIX) {
        let (frame, name) = rest.split_once('/').ok_or_else(|| format!("{handle:?} names no valid sprite art handle"))?;
        let frame = frame.parse::<u32>().map_err(|_| format!("{handle:?} names no valid sprite frame"))?;
        return Ok(Handle::Sprite { name: non_empty(handle, "sprite", name)?, frame });
    }
    if let Some(rest) = handle.strip_prefix(FIRST_SPRITE_PREFIX) {
        return rest.split(';').map(|name| non_empty(handle, "sprite", name)).collect::<Result<_, _>>().map(Handle::FirstSprite);
    }
    if let Some(rest) = handle.strip_prefix(PORTRAIT_PREFIX) {
        let (kind, identity) = rest.split_once('/').ok_or_else(|| format!("{handle:?} names no valid portrait art handle"))?;
        let kind = kind.parse::<u32>().map_err(|_| format!("{handle:?} names no valid portrait kind"))?;
        return Ok(Handle::Portrait { kind, identity: non_empty(handle, "portrait", identity)? });
    }
    if let Some(rest) = handle.strip_prefix(RESOURCE_PREFIX) {
        let (ordinal, token) = rest.split_once('/').ok_or_else(|| format!("{handle:?} names no valid resource art handle"))?;
        let ordinal = ordinal.parse::<u32>().ok().filter(|&n| n > 0).ok_or_else(|| format!("{handle:?} names no valid resource ordinal"))?;
        return Ok(Handle::Resource { token: non_empty(handle, "resource", token)?, ordinal });
    }
    if let Some(rest) = handle.strip_prefix(TEXT_ICON_PREFIX) {
        return Ok(Handle::TextIcon(non_empty(handle, "text icon", rest)?));
    }
    if let Some(rest) = handle.strip_prefix(TEMPLATE_PREFIX) {
        let (custom, unit) = rest.split_once('/').ok_or_else(|| format!("{handle:?} names no valid template art handle"))?;
        let custom = custom.parse::<u16>().map_err(|_| format!("{handle:?} names no valid template icon index"))?;
        let unit = if unit.is_empty() { None } else { Some(non_empty(handle, "template", unit)?) };
        return Ok(Handle::Template { custom, unit });
    }
    if let Some(rest) = handle.strip_prefix(BADGE_PREFIX) {
        return Ok(Handle::Badge { inner: non_empty(handle, "badge art", rest)? });
    }
    if let Some(rest) = handle.strip_prefix(ALPHA_PREFIX) {
        let (permille, inner) = rest.split_once('/').ok_or_else(|| format!("{handle:?} names no valid alpha art handle"))?;
        let permille = permille.parse::<u32>().map_err(|_| format!("{handle:?} names no valid alpha"))?;
        return Ok(Handle::Alpha { permille, inner: non_empty(handle, "alpha art", inner)? });
    }
    Err(format!("{handle:?} names no known art handle"))
}
