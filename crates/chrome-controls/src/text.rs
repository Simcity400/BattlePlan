use egui::{Color32, CornerRadius, FontFamily, FontId, RichText};
use scene_style::{ColourRole, RadiusRole, Tokens, TypeFamily, TypeRole, TypeStyle};

pub fn colour(tokens: &Tokens, role: ColourRole) -> Color32 {
    let c = tokens.colour(role);
    Color32::from_rgba_unmultiplied(c.srgb.r, c.srgb.g, c.srgb.b, scene_style::pack_alpha(c.alpha))
}

pub fn radius(tokens: &Tokens, role: RadiusRole) -> CornerRadius {
    CornerRadius::same(tokens.radius.get(role).round().clamp(0.0, f32::from(u8::MAX)) as u8)
}

pub fn last_resort_fonts<'a>(fonts: &mut egui::FontDefinitions, faces: impl IntoIterator<Item = (&'a str, &'static [u8], u32)>) {
    for (name, bytes, index) in faces {
        let key = format!("system {name}");
        if fonts.font_data.contains_key(&key) {
            continue;
        }
        fonts.font_data.insert(key.clone(), std::sync::Arc::new(egui::FontData { index, ..egui::FontData::from_static(bytes) }));
        for list in fonts.families.values_mut() {
            list.push(key.clone());
        }
    }
}

pub fn family_name(family: TypeFamily) -> &'static str {
    match family {
        TypeFamily::Interface => "interface",
        TypeFamily::Display => "display",
        TypeFamily::Tables => "tables",
        TypeFamily::Diagnostics => "diagnostics",
        TypeFamily::Figures => "figures",
    }
}

pub fn font_of(tokens: &Tokens, spec: &TypeStyle) -> FontId {
    let family = match spec.family {
        TypeFamily::Interface => None,
        owned if tokens.typography.owns(owned) => Some(FontFamily::Name(family_name(owned).into())),
        _ => None,
    };
    let family = family.unwrap_or(if spec.tabular { FontFamily::Monospace } else { FontFamily::Proportional });
    FontId::new(spec.size, family)
}

pub fn font_id(tokens: &Tokens, role: TypeRole) -> FontId {
    font_of(tokens, &tokens.type_scale.get(role))
}

pub fn rich_text(tokens: &Tokens, text: impl Into<String>, role: TypeRole, ink: Color32) -> RichText {
    styled_text(tokens, text, &tokens.type_scale.get(role), ink)
}

pub fn styled_text(tokens: &Tokens, text: impl Into<String>, spec: &TypeStyle, ink: Color32) -> RichText {
    RichText::new(text).font(font_of(tokens, spec)).color(ink).variation(b"wght", f32::from(spec.weight)).extra_letter_spacing(spec.tracking)
}
