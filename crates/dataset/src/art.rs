use std::sync::Arc;

use widget_core::Art;

pub const FLAG_PREFIX: &str = "flag-chain/1/";
pub const EQUIPMENT_SPRITE_PREFIX: &str = "equipment/1/sprite/";
pub const EQUIPMENT_PATH_PREFIX: &str = "equipment/1/path/";
pub const EQUIPMENT_UNRESOLVED_PREFIX: &str = "equipment/1/unresolved/";
pub const UNIT_PREFIX: &str = "unit/1/";
pub const SPRITE_PREFIX: &str = "sprite/1/";
pub const PORTRAIT_PREFIX: &str = "portrait/1/";
pub const RESOURCE_PREFIX: &str = "resource/1/";
pub const TEXT_ICON_PREFIX: &str = "text-icon/1/";
pub const TEMPLATE_PREFIX: &str = "template/1/";
pub const STAND_IN_PREFIX: &str = "stand-in/1/";
pub const BADGE_PREFIX: &str = "badge/1/";
pub const ALPHA_PREFIX: &str = "alpha/1/";

pub const FALLBACK: &str = "GFX_default_fallback_texture";
pub const IDEA_UNKNOWN: &str = "GFX_idea_unknown";
pub const GOAL_UNKNOWN: &str = "GFX_goal_unknown";
pub const DECISION_UNKNOWN: &str = "GFX_decision_unknown";
pub const TRAIT_UNKNOWN: &str = "GFX_trait_unknown";
pub const PORTRAIT_UNKNOWN: &str = "GFX_portrait_unknown";
pub const UNIT_UNKNOWN: &str = "GFX_unit_category_unknown";
pub const EVENT_UNKNOWN: &str = "GFX_report_event_PLACEHOLDER";

pub const EQUIPMENT_TYPE_ABSENT_REASON: &str = "No equipment type icon sprite is defined in the recording's content";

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
    Portrait { kind: u32, identity: &'a str },
    Resource { token: &'a str, ordinal: u32 },
    TextIcon(&'a str),
    Template { custom: u16, unit: Option<&'a str> },
    Badge { window: &'a str, icon: &'a str, text_box: &'a str, text: &'a str, inner: &'a str },
    Alpha { permille: u32, inner: &'a str },
}

pub fn badge(window: &str, icon: &str, text_box: &str, text: &str, art: &Art) -> Art {
    Art::new(format!("{BADGE_PREFIX}{window}/{icon}/{text_box}/{text}/{}", art.handle), text)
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
    stand_in(handle).1.strip_prefix(widget_core::art::MISSING_PREFIX)
}

pub fn stand_in(handle: &str) -> (Option<&str>, &str) {
    handle.strip_prefix(STAND_IN_PREFIX).and_then(|rest| rest.split_once('/')).map_or((None, handle), |(stand_in, inner)| (Some(stand_in), inner))
}

pub fn placeholders(handle: &str) -> Vec<&str> {
    let (stand_in, inner) = stand_in(handle);
    let (kind, drawn) = match parse(inner) {
        Err(_) if missing_reason(handle).is_some() => (None, None),
        Ok(Handle::Flag(_) | Handle::Badge { .. }) | Err(_) => return Vec::new(),
        Ok(Handle::Alpha { inner, .. }) => return placeholders(inner),
        Ok(Handle::Portrait { .. }) => (Some(PORTRAIT_UNKNOWN), None),
        Ok(Handle::Unit(_) | Handle::Template { .. }) => (Some(UNIT_UNKNOWN), None),
        Ok(Handle::Sprite { name, .. }) => (None, Some(name)),
        Ok(Handle::Equipment(_) | Handle::Resource { .. } | Handle::TextIcon(_)) => (None, None),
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
        let mut parts = rest.splitn(5, '/');
        let mut next = |what: &str| non_empty(handle, what, parts.next().unwrap_or_default());
        return Ok(Handle::Badge { window: next("badge window")?, icon: next("badge icon")?, text_box: next("badge text box")?, text: next("badge text")?, inner: next("badge art")? });
    }
    if let Some(rest) = handle.strip_prefix(ALPHA_PREFIX) {
        let (permille, inner) = rest.split_once('/').ok_or_else(|| format!("{handle:?} names no valid alpha art handle"))?;
        let permille = permille.parse::<u32>().map_err(|_| format!("{handle:?} names no valid alpha"))?;
        return Ok(Handle::Alpha { permille, inner: non_empty(handle, "alpha art", inner)? });
    }
    Err(format!("{handle:?} names no known art handle"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_handles_round_trip_every_kind() {
        let built_flag = flag(["ZZA_zeal", "ZZA"], "ZZA");
        assert_eq!(&*built_flag.handle, "flag-chain/1/ZZA_zeal;ZZA");
        assert_eq!(&*built_flag.short, "ZZA");
        assert_eq!(parse(&built_flag.handle), Ok(Handle::Flag(vec!["ZZA_zeal", "ZZA"])));

        let eq_sprite = equipment(EquipmentIcon::Sprite("GFX_zz_carbine"), "carbine");
        assert_eq!(&*eq_sprite.short, "carbine");
        assert_eq!(parse(&eq_sprite.handle), Ok(Handle::Equipment(EquipmentIcon::Sprite("GFX_zz_carbine"))));

        let eq_path = equipment(EquipmentIcon::Path("gfx/interface/zz_carbine.dds"), "carbine");
        assert_eq!(parse(&eq_path.handle), Ok(Handle::Equipment(EquipmentIcon::Path("gfx/interface/zz_carbine.dds"))));

        let eq_unresolved = equipment(EquipmentIcon::Unresolved(EQUIPMENT_TYPE_ABSENT_REASON), "carbine");
        assert_eq!(parse(&eq_unresolved.handle), Ok(Handle::Equipment(EquipmentIcon::Unresolved(EQUIPMENT_TYPE_ABSENT_REASON))));

        let built_template = template(121, Some("zq_headquarters"), "HQ");
        assert_eq!(&*built_template.short, "HQ");
        assert_eq!(parse(&built_template.handle), Ok(Handle::Template { custom: 121, unit: Some("zq_headquarters") }));
        assert_eq!(parse(&template(3, None, "custom").handle), Ok(Handle::Template { custom: 3, unit: None }));

        let built_unit = unit("zz_troopers", "TR");
        assert_eq!(&*built_unit.short, "TR");
        assert_eq!(parse(&built_unit.handle), Ok(Handle::Unit("zz_troopers")));

        let built_badge = badge("zz_window", "zz_bg", "zz_level", "8", &alpha(1540, &sprite("GFX_zz_badge", "badge")));
        assert_eq!(parse(&built_badge.handle), Ok(Handle::Badge { window: "zz_window", icon: "zz_bg", text_box: "zz_level", text: "8", inner: "alpha/1/1540/sprite/1/0/GFX_zz_badge" }));
        let lifted = alpha(1540, &sprite("GFX_zz_badge", "badge"));
        assert_eq!(parse(&lifted.handle), Ok(Handle::Alpha { permille: 1540, inner: "sprite/1/0/GFX_zz_badge" }));

        let built_sprite = sprite("GFX_zz_medal", "medal");
        assert_eq!(&*built_sprite.short, "medal");
        assert_eq!(parse(&built_sprite.handle), Ok(Handle::Sprite { name: "GFX_zz_medal", frame: 0 }));

        let built_frame = sprite_frame("GFX_zz_strip", 3, "strip");
        assert_eq!(parse(&built_frame.handle), Ok(Handle::Sprite { name: "GFX_zz_strip", frame: 3 }));

        let portrait_sprite = portrait(0, "GFX_zz_leader", "LD");
        assert_eq!(&*portrait_sprite.short, "LD");
        assert_eq!(parse(&portrait_sprite.handle), Ok(Handle::Portrait { kind: 0, identity: "GFX_zz_leader" }));

        let portrait_path = portrait(1, "gfx/leaders/ZZA/zz_leader.dds", "LD");
        assert_eq!(parse(&portrait_path.handle), Ok(Handle::Portrait { kind: 1, identity: "gfx/leaders/ZZA/zz_leader.dds" }));

        let built_resource = resource("zz_ore", 2, "ore");
        assert_eq!(&*built_resource.short, "ore");
        assert_eq!(parse(&built_resource.handle), Ok(Handle::Resource { token: "zz_ore", ordinal: 2 }));

        let built_text_icon = text_icon("zz_quill_icon", "Quills");
        assert_eq!(&*built_text_icon.short, "Quills");
        assert_eq!(parse(&built_text_icon.handle), Ok(Handle::TextIcon("zz_quill_icon")));
        assert_eq!(parse(&text_icon("zz_strip|2", "S").handle), Ok(Handle::TextIcon("zz_strip|2")));
    }

    #[test]
    fn art_handles_reject_unknown_and_malformed_inputs() {
        for bad in [
            "",
            "ZZA",
            "unknown/1/foo",
            "flag-chain/1/",
            "flag-chain/1/ZZA;",
            "flag-chain/1/;ZZA",
            "equipment/1/sprite/",
            "equipment/1/path/",
            "equipment/1/unresolved/",
            "equipment/1/sprite/bad\0name",
            "unit/1/",
            "unit/1/bad\0unit",
            "sprite/1/no_frame",
            "sprite/1/abc/GFX_x",
            "sprite/1/0/",
            "sprite/1/0/bad\0sprite",
            "portrait/1/no_kind",
            "portrait/1/abc/GFX_p",
            "portrait/1/0/",
            "resource/1/0/zz_ore",
            "resource/1/1/",
            "resource/1/abc/zz_ore",
            "text-icon/1/",
            "text-icon/1/bad\0icon",
            "template/1/",
            "template/1/7",
            "template/1/-1/zq_unit",
            "template/1/70000/zq_unit",
            "template/1/7/bad\0unit",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn a_custom_template_icon_index_is_read_as_the_game_narrows_it() {
        assert_eq!(custom_icon_index(121), Some(121));
        assert_eq!(custom_icon_index(-1), None);
        assert_eq!(custom_icon_index(0x1_0007), Some(7));
        assert_eq!(custom_icon_index(0x8000), None);
        assert_eq!(template_sprite(121), "GFX_div_templ_121_large");
    }

    #[test]
    fn equipment_type_builds_sprite_or_named_unresolved_handle() {
        use crate::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, TokenOf};
        struct Icons;
        impl DefinitionSource for Icons {
            fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
            fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
            fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
            fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
            fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
            fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
            fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
            fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
            fn equipment_type_icon(&self, archetype: &str, tag: Option<&str>) -> Result<Option<String>, String> {
                match (archetype, tag) {
                    ("zq_rifle_kit", Some("KRR")) => Ok(Some("GFX_KRR_zq_rifle_kit_medium".to_owned())),
                    ("zq_rifle_kit", _) => Ok(Some("GFX_zq_rifle_kit_medium".to_owned())),
                    ("zq_broken", _) => Err("sprite catalogue refused".to_owned()),
                    _ => Ok(None),
                }
            }
            fn digest(&self, hash: &mut Hasher) {
                hash.update(b"icons");
            }
        }
        let defs = Definitions::with_source(Arc::new(Icons));
        let tag_art = equipment_type(&defs, "zq_rifle_kit", Some("KRR"), "Rifle kit");
        assert_eq!(parse(&tag_art.handle), Ok(Handle::Equipment(EquipmentIcon::Sprite("GFX_KRR_zq_rifle_kit_medium"))));
        let generic_art = equipment_type(&defs, "zq_rifle_kit", None, "Rifle kit");
        assert_eq!(parse(&generic_art.handle), Ok(Handle::Equipment(EquipmentIcon::Sprite("GFX_zq_rifle_kit_medium"))));
        let absent = equipment_type(&defs, "zq_absent", Some("KRR"), "Absent");
        assert_eq!(parse(&absent.handle), Ok(Handle::Equipment(EquipmentIcon::Unresolved(EQUIPMENT_TYPE_ABSENT_REASON))));
        let err = equipment_type(&defs, "zq_broken", None, "Broken");
        assert_eq!(parse(&err.handle), Ok(Handle::Equipment(EquipmentIcon::Unresolved("sprite catalogue refused"))));
        let unopened = equipment_type(&Definitions::default(), "zq_rifle_kit", None, "Rifle kit");
        assert!(matches!(parse(&unopened.handle), Ok(Handle::Equipment(EquipmentIcon::Unresolved(why))) if why.contains("not opened")));
    }

    #[test]
    fn a_missing_picture_stands_in_with_the_games_own_placeholder_for_its_kind_then_the_generic_one() {
        let idea = standing_in(IDEA_UNKNOWN, sprite("GFX_idea_zz_rain", "Rain"));
        assert_eq!(&*idea.short, "Rain");
        assert_eq!(stand_in(&idea.handle), (Some(IDEA_UNKNOWN), "sprite/1/0/GFX_idea_zz_rain"));
        assert_eq!(parse(&idea.handle), Ok(Handle::Sprite { name: "GFX_idea_zz_rain", frame: 0 }), "a stand-in leaves the picture it stands in for");
        assert_eq!(placeholders(&idea.handle), [IDEA_UNKNOWN, FALLBACK]);
        assert_eq!(placeholders(&sprite(GOAL_UNKNOWN, "Focus").handle), [FALLBACK], "a picture that is the placeholder already falls to the generic one");
        assert_eq!(placeholders(&portrait(1, "gfx/leaders/zz_leader.dds", "LD").handle), [PORTRAIT_UNKNOWN, FALLBACK], "a portrait stands in with the unknown portrait");
        assert_eq!(placeholders(&unit("zz_troopers", "TR").handle), [UNIT_UNKNOWN, FALLBACK]);
        assert_eq!(placeholders(&template(121, None, "custom").handle), [UNIT_UNKNOWN, FALLBACK]);
        assert_eq!(placeholders(&equipment(EquipmentIcon::Sprite("GFX_zz_carbine"), "eq").handle), [FALLBACK]);
        assert_eq!(placeholders(&resource("zz_ore", 1, "ore").handle), [FALLBACK]);
        assert!(placeholders(&flag(["ZZA"], "ZZA").handle).is_empty(), "the game draws no placeholder for a flag");
        assert!(placeholders(&standing_in(TRAIT_UNKNOWN, flag(["ZZA"], "ZZA")).handle).is_empty());
        let unread = unknown(GOAL_UNKNOWN, "Focus", "The focus tree is unreadable");
        assert_eq!((&*unread.short, unread.why_missing()), ("Focus", None), "a picture that cannot be found still asks for its kind's placeholder");
        assert_eq!(placeholders(&unread.handle), [GOAL_UNKNOWN, FALLBACK]);
        assert_eq!(missing_reason(&unread.handle), Some("The focus tree is unreadable"));
        assert_eq!(missing_reason(&idea.handle), None);
        assert_eq!(stand_in("sprite/1/0/GFX_zz"), (None, "sprite/1/0/GFX_zz"));
        assert!(parse("stand-in/1/GFX_idea_unknown").is_err(), "a stand-in alone names no picture");
    }
}
