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

pub const EQUIPMENT_POOL_REASON: &str = "Equipment icon uses a graphics pool chosen from country, ideology, culture, faction and continent at the hour";
pub const EQUIPMENT_FALLBACK_REASON: &str = "Equipment icon uses fallback rules over country, culture, technology and equipment family at the hour";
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

pub fn recorded_equipment_icon(icon_active: u8, icon_kind: u32, icon: &[u8]) -> EquipmentIcon<'_> {
    if icon_kind == 1 && icon == b"." {
        return EquipmentIcon::Unresolved(EQUIPMENT_POOL_REASON);
    }
    if icon_active == 0 {
        return EquipmentIcon::Unresolved(EQUIPMENT_FALLBACK_REASON);
    }
    let Ok(text) = std::str::from_utf8(icon) else {
        return EquipmentIcon::Unresolved("Recorded equipment icon is not UTF-8");
    };
    if text.is_empty() || text.contains('\0') {
        return EquipmentIcon::Unresolved("Recorded equipment icon is empty");
    }
    match icon_kind {
        0 => EquipmentIcon::Sprite(text),
        1 => EquipmentIcon::Path(text),
        _ => EquipmentIcon::Unresolved("Recorded equipment icon has an unsupported kind"),
    }
}

pub fn unit(unit: &str, short: impl Into<Arc<str>>) -> Art {
    Art::new(format!("{UNIT_PREFIX}{unit}"), short)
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

fn non_empty<'a>(handle: &str, kind: &str, text: &'a str) -> Result<&'a str, String> {
    if text.is_empty() || text.contains('\0') {
        return Err(format!("{handle:?} names no valid {kind} art handle"));
    }
    Ok(text)
}

pub fn parse(handle: &str) -> Result<Handle<'_>, String> {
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

        let eq_unresolved = equipment(EquipmentIcon::Unresolved(EQUIPMENT_POOL_REASON), "carbine");
        assert_eq!(parse(&eq_unresolved.handle), Ok(Handle::Equipment(EquipmentIcon::Unresolved(EQUIPMENT_POOL_REASON))));

        let built_unit = unit("zz_troopers", "TR");
        assert_eq!(&*built_unit.short, "TR");
        assert_eq!(parse(&built_unit.handle), Ok(Handle::Unit("zz_troopers")));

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
        ] {
            assert!(parse(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn recorded_equipment_icon_distinguishes_explicit_icons_from_hour_dependent_rules() {
        assert_eq!(recorded_equipment_icon(1, 0, b"GFX_zz_carbine"), EquipmentIcon::Sprite("GFX_zz_carbine"));
        assert_eq!(recorded_equipment_icon(1, 1, b"gfx/interface/zz_carbine.dds"), EquipmentIcon::Path("gfx/interface/zz_carbine.dds"));
        assert_eq!(recorded_equipment_icon(1, 1, b"."), EquipmentIcon::Unresolved(EQUIPMENT_POOL_REASON));
        assert_eq!(recorded_equipment_icon(0, 1, b"."), EquipmentIcon::Unresolved(EQUIPMENT_POOL_REASON));
        assert_eq!(recorded_equipment_icon(0, 0, b"GFX_zz_carbine"), EquipmentIcon::Unresolved(EQUIPMENT_FALLBACK_REASON));
        assert!(matches!(recorded_equipment_icon(1, 0, b""), EquipmentIcon::Unresolved(why) if why.contains("empty")));
        assert!(matches!(recorded_equipment_icon(1, 0, b"\xff"), EquipmentIcon::Unresolved(why) if why.contains("UTF-8")));
        assert!(matches!(recorded_equipment_icon(1, 2, b"GFX_zz_carbine"), EquipmentIcon::Unresolved(why) if why.contains("unsupported")));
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
}
