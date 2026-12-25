//! What a window holds, line by line, for the comparison with the port.
use super::{Drawn, TooltipAnchor, Widget, Window, binding::Bindings};
use std::{collections::BTreeMap, fmt::Write as _};

pub fn word(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"_./:-,=".contains(&byte) { out.push(byte as char) } else { write!(out, "%{byte:02x}").unwrap() }
    }
    if out.is_empty() { "%".into() } else { out }
}
fn f(value: f32) -> String { format!("{:08x}", if value.is_nan() { 0x7fc0_0000 } else { value.to_bits() }) }
fn fs(values: &[f32]) -> String { values.iter().map(|&value| f(value)).collect::<Vec<_>>().join("/") }
fn anchor(own: TooltipAnchor) -> String {
    match own {
        TooltipAnchor::Pointer => "Pointer".into(),
        TooltipAnchor::NavalWindow => "NavalWindow".into(),
        TooltipAnchor::Authored(_) => "Authored".into(),
        TooltipAnchor::At { x, y, below } => format!("At/{x}/{y}/{}", u8::from(below)),
    }
}
fn widget(out: &mut Vec<String>, path: &str, own: &Widget) {
    let mut line = format!("value {}", word(path));
    let mut say = |key: &str, value: Option<String>| if let Some(value) = value { write!(line, " {key} {value}").unwrap() };
    say("text", own.text.as_deref().map(word));
    say("lines", own.text_scroll_lines.filter(|&on| on).map(|_| "1".into()));
    say("hover", own.tooltip.as_deref().map(word));
    say("later", own.tooltip_description.as_deref().map(word));
    say("keys", own.tooltip_shortcut.as_deref().map(word));
    say("anchor", Some(own.tooltip_anchor).filter(|own| *own != TooltipAnchor::Pointer).map(anchor));
    say("owned", own.hover_owned.then(|| "1".into()));
    say("sprite", own.sprite.as_deref().map(word));
    say("retain", own.retain_sprite.then(|| "1".into()));
    say("flag", own.flag.as_deref().map(word));
    say("fill", own.fill.map(f));
    say("progress", own.progress.map(|own| own.to_string()));
    say("frame", own.frame.map(|own| own.to_string()));
    say("rotation", own.rotation.map(f));
    say("stretch", own.stretch.map(f));
    say("scale", own.scale.map(f));
    say("caret", own.caret.map(|own| own.to_string()));
    say("opacity", own.opacity.map(f));
    say("color", own.color.map(|own| fs(&own)));
    say("enabled", own.enabled.map(|own| u8::from(own).to_string()));
    say("hidden", own.hidden.then(|| "1".into()));
    say("size", own.size.map(|own| fs(&own)));
    say("offset", Some(own.offset).filter(|own| *own != [0.0; 2]).map(|own| fs(&own)));
    say("template", own.entry_template.as_deref().map(word));
    say("traits", own.trait_row.map(|own| own.to_string()));
    say("rows", Some(own.entries.len()).filter(|&count| count > 0).map(|count| count.to_string()));
    out.push(line);
    for (at, row) in own.entries.iter().enumerate() {
        if let Some(name) = own.entry_templates.get(&at) { out.push(format!("row {} {}", word(&format!("{path}#{at}")), word(name))); }
        values(out, &format!("{path}#{at}/"), row);
    }
}
fn values(out: &mut Vec<String>, before: &str, own: &BTreeMap<String, Widget>) { for (path, one) in own { widget(out, &format!("{before}{path}"), one) } }
fn bindings(own: &Bindings) -> Vec<String> {
    let mut out = Vec::new();
    values(&mut out, "", &own.values);
    values(&mut out, "tactics/", &own.tactics.values);
    for (at, row) in own.tactics.entries.iter().enumerate() { values(&mut out, &format!("tactics#{at}/"), row) }
    for (side, list) in own.entries.iter().enumerate() {
        for (at, (unit, row)) in list.iter().enumerate() {
            out.push(format!("division {side} {at} {unit}"));
            values(&mut out, &format!("division#{side}#{at}/"), row);
        }
    }
    for (at, row) in own.naval_entries.iter().enumerate() {
        out.push(format!("ship {at} {} {:?} {} {} {} {:?}", row.side, row.layout, u8::from(row.unknown), word(&row.grid), fs(&row.size), row.battle_slots).replace(", ", ","));
        if let Some(offset) = row.offset { out.push(format!("ship_at {at} {}", fs(&offset))); }
        values(&mut out, &format!("ship#{at}/"), &row.values);
    }
    if let Some(chart) = &own.air_chart {
        for (at, graph) in chart.graphs.iter().enumerate() { out.push(format!("chart {at} {}", graph.iter().map(|point| fs(point)).collect::<Vec<_>>().join(" "))) }
    }
    for line in &own.warnings { out.push(format!("warning {}", word(line))) }
    for (why, count) in own.refused() { out.push(format!("refused {count} {}", word(why))) }
    out
}
impl Window {
    pub fn told(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(cached) = &self.cached {
            out.push(format!("shown {}", u8::from(cached.shown)));
            if let Some(held) = &cached.held { out.push(format!("held {}", word(held))) }
            if let Some((_, own)) = &cached.contents { out.extend(bindings(own)) }
        }
        out
    }
}
impl Drawn {
    pub fn told(&self) -> Vec<String> {
        let mut out = vec![format!("rect {}", fs(&self.rect))];
        for own in &self.areas { out.push(format!("area {}", fs(own))) }
        for (name, own) in [("close", self.close), ("dismiss", self.dismiss), ("details_button", self.result_details_button), ("tactics_button", self.tactics_button), ("tactics_close", self.tactics_close), ("tactics", self.tactics_rect)] {
            if let Some(own) = own { out.push(format!("{name} {}", fs(&own))) }
        }
        for (own, target) in &self.lists { out.push(format!("list {} {} {} {}", u8::from(target.popup), word(&target.path), u8::from(target.vertical), fs(own))) }
        for (own, target, step) in &self.scroll_buttons { out.push(format!("scroll {} {} {step} {}", u8::from(target.popup), word(&target.path), fs(own))) }
        for own in &self.tooltips {
            let say = |text: &Option<super::HoverText>| text.as_deref().map_or("-".into(), word);
            out.push(format!("hover {} {} {} {} {}", fs(&own.rect), say(&own.text), say(&own.description), say(&own.shortcut), anchor(own.anchor)));
        }
        for (why, count) in &self.refused { out.push(format!("undrawn {count} {}", word(why))) }
        out
    }
}
