use super::{Arg, Context, Tooltip, line};
use content_reader_parser::fixed5::fixed5_to_string;
use replay_data::{rows::IntelNetworkRow, rows::tables};
use viewer_native_gui::native_text::{COLOR, FLAG};

const ONE: i64 = 100_000;
const FULL_STRENGTH: i64 = 100 * ONE;
const BONUS: &str = "intel_network_state_level_bonus";
const PENALTY: &str = "intel_network_state_level_penalty";

trait Source {
    fn loc(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<String, String>;
    fn slot(&self, raw: u32) -> Result<u32, String>;
    fn tag(&self, slot: u32) -> Result<String, String>;
    fn marked(&self, slot: u32) -> Result<String, String>;
    fn state_name(&self) -> Result<String, String>;
    fn effects(&self, token: &str, scale: i64) -> Result<String, String>;
    fn base_target(&self) -> Result<i64, String>;
}

impl Source for Context<'_> {
    fn loc(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<String, String> {
        Context::loc(self, key, args)
    }
    fn slot(&self, raw: u32) -> Result<u32, String> {
        Context::slot(self, raw)
    }
    fn tag(&self, slot: u32) -> Result<String, String> {
        self.countries.tag(slot, "country naming operands absent")
    }
    fn marked(&self, slot: u32) -> Result<String, String> {
        self.marked_slot(slot)
    }
    fn state_name(&self) -> Result<String, String> {
        Context::state_name(self)
    }
    fn effects(&self, token: &str, scale: i64) -> Result<String, String> {
        self.scaled_static_modifiers(token, scale)
    }
    fn base_target(&self) -> Result<i64, String> {
        self.content.province_hover.network_base_target.clone()
    }
}

#[derive(Clone, Copy)]
struct Hover<'a> {
    state: u32,
    controller: u32,
    ours: u32,
    rows: &'a [IntelNetworkRow],
}

pub(super) fn append(context: &Context, out: &mut Tooltip) {
    let state = context.province.state;
    if state == 0 {
        return;
    }
    let frame = context.frame;
    let section = (|| {
        let controller = frame
            .complete::<tables::States>()
            .map_err(|e| e.to_string())?
            .iter()
            .find(|row| row.id == state)
            .ok_or("state row absent")?
            .controller;
        let rows = frame
            .complete::<tables::IntelNetworks>()
            .map_err(|e| e.to_string())?;
        text(
            context,
            &Hover {
                state,
                controller,
                ours: context.vision.ours(),
                rows,
            },
        )
    })();
    line(out, "intel network", 0, section);
}

fn highlighted(text: &str) -> String {
    format!("{COLOR}H{text}{COLOR}!")
}

fn trailing_newlines(text: &mut String, count: usize) {
    if text.is_empty() {
        return;
    }
    let held = text
        .bytes()
        .rev()
        .take(count)
        .take_while(|&b| b == b'\n')
        .count();
    text.extend(std::iter::repeat_n('\n', count - held));
}

fn indented(text: &str) -> String {
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        if line != "\n" {
            out.push_str("  ");
        }
        out.push_str(line);
    }
    out
}

fn text(context: &impl Source, hover: &Hover) -> Result<String, String> {
    let Hover {
        state,
        controller,
        ours,
        rows,
    } = *hover;
    if controller == 0 {
        return Ok(String::new());
    }
    let controller_slot = context.slot(controller)?;
    let mut node = None;
    for row in rows {
        if row.state_id == state as i32
            && context.slot(row.owner_country)? == ours
            && context.slot(row.target_country)? == controller_slot
        {
            node = Some(row);
            break;
        }
    }
    let flag = format!("{FLAG}{}", context.tag(controller_slot)?);
    let name = context.state_name()?;
    let place = [("STATE", Arg::Text(&name)), ("FLAG", Arg::Text(&flag))];
    let Some(node) = node.filter(|row| row.local_strength_raw > 0) else {
        return context.loc("NO_INTEL_NETWORK_IN_STATE", &place);
    };
    let mut text = context.loc("INTEL_NETWORK_IN_STATE", &place)?;
    if node.subnetwork_quiet != 0 {
        trailing_newlines(&mut text, 2);
        text.push_str(&context.loc("QUIET_INTEL_NETWORK_IN_STATE_DESC", &[])?);
        return Ok(text);
    }
    trailing_newlines(&mut text, 1);
    text.push_str(&highlighted(&context.loc(
        "INTEL_NETWORK_STRENGTH",
        &[("STRENGTH", Arg::Fixed5(node.local_strength_raw))],
    )?));
    text.push('\n');
    text.push_str(&highlighted(&context.loc(
        "INTEL_NETWORK_DAILY_GROWTH",
        &[("GROWTH", Arg::Fixed5(node.gain_raw))],
    )?));
    let growth = growth(context, node)?;
    if !growth.is_empty() {
        text.push('\n');
        text.push_str(&indented(&growth));
    }
    if let Some(target) = node
        .strength_target_raw
        .filter(|_| node.subnetwork_selector >= 0)
    {
        text.push('\n');
        let cap = target.clamp(0, FULL_STRENGTH);
        let colour = if cap < FULL_STRENGTH { 'R' } else { 'Y' };
        let value = format!("{COLOR}{colour}{}%{COLOR}!", fixed5_to_string(cap, 0));
        text.push_str(&highlighted(
            &context.loc("INTEL_NETWORK_STRENGTH_CAP", &[("CAP", Arg::Text(&value))])?,
        ));
        let parts = cap_parts(context, node)?;
        if !parts.is_empty() {
            text.push('\n');
            text.push_str(&indented(&parts));
        }
    }
    let scale = effect_scale(node.local_strength_raw);
    for (country, modifier) in [(None, BONUS), (Some(controller), PENALTY)] {
        trailing_newlines(&mut text, 2);
        let country = match country {
            None => context.marked(ours)?,
            Some(raw) => context.marked(context.slot(raw)?)?,
        };
        text.push_str(&context.loc("EFFECTS_FOR_COUNTRY", &[("COUNTRY", Arg::Text(&country))])?);
        text.push('\n');
        text.push_str(&context.effects(modifier, scale)?);
    }
    Ok(text)
}

fn effect_scale(strength: i64) -> i64 {
    if matches!(strength, i64::MAX | i64::MIN) || strength == i64::MIN + 1 {
        return i64::from(u32::MAX);
    }
    strength.wrapping_mul(ONE) / (FULL_STRENGTH)
}

fn growth(context: &impl Source, node: &IntelNetworkRow) -> Result<String, String> {
    let value = |key: &str, value: i64| context.loc(key, &[("VALUE", Arg::Fixed5(value))]);
    let Some(factor) = node
        .gain_factor_raw
        .filter(|_| node.subnetwork_selector >= 0)
    else {
        return value("INTEL_NETWORK_STRENGTH_GROWTH_OUT_OF_RANGE", node.gain_raw);
    };
    let gain = node.gain_raw;
    if gain < 0 {
        return value("INTEL_NETWORK_STRENGTH_GROWTH_OVER_CAP", gain);
    }
    if gain == 0 {
        let colour = if node.local_strength_raw == FULL_STRENGTH {
            'Y'
        } else {
            'R'
        };
        let text = context.loc("INTEL_NETWORK_STRENGTH_GROWTH_AT_CAP", &[])?;
        return Ok(format!("{COLOR}{colour}{text}{COLOR}!"));
    }
    let mut text = String::new();
    if node.gain_from_operatives_raw != 0 {
        text.push_str(&value(
            "INTEL_NETWORK_STRENGTH_GROWTH_FROM_OPERATIVE",
            node.gain_from_operatives_raw,
        )?);
    }
    if node.gain_from_adjacency_raw != 0 {
        text.push('\n');
        text.push_str(&value(
            "INTEL_NETWORK_STRENGTH_GROWTH_FROM_ADJACENCY",
            node.gain_from_adjacency_raw,
        )?);
    }
    if factor != ONE {
        text.push('\n');
        text.push_str(&value(
            "INTEL_NETWORK_STRENGTH_GROWTH_ENEMY_FACTOR",
            factor.wrapping_sub(ONE),
        )?);
    }
    Ok(text)
}

fn cap_parts(context: &impl Source, node: &IntelNetworkRow) -> Result<String, String> {
    let base = context.base_target()?;
    let mut text = context.loc("STAT_BASE_VALUE", &[])?;
    text.push_str(&format!("{COLOR}Y{}{COLOR}!", fixed5_to_string(base, 0)));
    for (key, part) in [
        (
            "INTEL_NETWORK_STRENGTH_CAP_FROM_OPERATIVE",
            node.target_from_operatives_raw,
        ),
        (
            "INTEL_NETWORK_STRENGTH_CAP_FROM_COUNTER_INTELLIGENCE",
            node.target_from_counterintelligence_raw,
        ),
    ] {
        let part = part.ok_or("subnetwork target parts absent")?;
        if part != 0 {
            text.push('\n');
            text.push_str(&context.loc(key, &[("VALUE", Arg::Fixed5(part))])?);
        }
    }
    Ok(text)
}
