mod layout;
mod marks;

#[cfg(test)]
mod tests;

use scene_marks::Rect;
use widget_core::fact::Shown;
use widget_core::list::{ListEvent, ListRules};
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Bound, Ctx, Drawn, Family, Input, Intent, Out, Previous, TextValue, Value};
use widget_models::upgrades::{Branch, Held, Upgrade, UpgradesDelta, UpgradesModel};

pub use layout::{Size, UpgradesLayout, UpgradesState, UpgradesTarget, latest, working};
pub use marks::{BRANCHES, LATEST, State, list_key, state};

pub const NOT_UPGRADED: &str = "Not Upgraded";
pub const IN_PROGRESS: &str = "In Progress";
pub const ACQUIRED: &str = "Acquired";
pub const PROGRESS: &str = "Progress";
pub const STARTED: &str = "Started";
pub const LEFT: &str = "Left";
pub const LEVEL: &str = "Level";
pub const UPGRADES: &str = "Upgrades";

pub struct Upgrades;

impl Family for Upgrades {
    type Model = UpgradesModel;
    type State = UpgradesState;
    type Layout = UpgradesLayout;
    type Target = UpgradesTarget;
    type Hover = Option<UpgradesTarget>;

    fn retime(_: &UpgradesModel, _: &UpgradesLayout, hour: i32) -> Option<UpgradesDelta> {
        Some(UpgradesDelta { hour: Some(hour), ..UpgradesDelta::default() })
    }

    fn layout(model: &UpgradesModel, next: Option<&UpgradesModel>, state: &UpgradesState, body: Rect, cx: &Ctx<'_>) -> UpgradesLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn relayout(model: &UpgradesModel, next: Option<&UpgradesModel>, state: &UpgradesState, body: Rect, cx: &Ctx<'_>, _: Previous<'_, Upgrades>) -> UpgradesLayout {
        layout::layout(model, next, state, body, cx)
    }

    fn marks(model: &UpgradesModel, layout: &UpgradesLayout, state: &UpgradesState, cx: &Ctx<'_>, out: &mut Out<UpgradesTarget>) {
        marks::marks(model, layout, state, cx, out);
    }

    fn reduce(_: &UpgradesModel, layout: &UpgradesLayout, state: &UpgradesState, input: &Input<UpgradesTarget>, cx: &Ctx<'_>) -> (UpgradesState, Vec<Intent>) {
        let (list, events) = state.list.reduce(input, layout, &ListRules::of(cx));
        let intents = events
            .into_iter()
            .filter_map(|e| match e {
                ListEvent::Activate(_) => None,
                ListEvent::Menu => Some(Intent::Control(widget_core::FrameControl::Menu)),
            })
            .collect();
        (UpgradesState { list }, intents)
    }

    fn hover(state: &UpgradesState) -> Option<UpgradesTarget> {
        state.list.hover.clone()
    }

    fn hovered(state: &UpgradesState, hover: Option<UpgradesTarget>) -> UpgradesState {
        let mut state = state.clone();
        state.list.hover = hover;
        state
    }

    fn rest(_: &UpgradesModel, _: &UpgradesLayout, _: &Option<UpgradesTarget>, rest: &widget_core::Rest<UpgradesTarget>) -> Option<UpgradesTarget> {
        rest.over.as_ref().map(|h| h.target.clone())
    }

    fn pointed(_: &UpgradesModel, state: &UpgradesState, layout: &UpgradesLayout) -> Option<UpgradesTarget> {
        state.list.pointed(layout)
    }

    fn scroll(state: &mut UpgradesState) -> Option<&mut widget_core::Scroll> {
        Some(&mut state.list.scroll)
    }

    fn settle(_: &UpgradesModel, layout: &UpgradesLayout, state: &UpgradesState) -> UpgradesState {
        UpgradesState { list: state.list.settled(layout) }
    }

    fn drawn(model: &UpgradesModel, _: &UpgradesLayout) -> Vec<Drawn> {
        drawn(model)
    }

    fn tooltip(model: &UpgradesModel, layout: &UpgradesLayout, target: &UpgradesTarget, posed: Option<Rect>) -> Option<Tooltip> {
        tooltip(model, layout, target).map(|t| Tooltip { anchor: posed.unwrap_or(t.anchor), ..t })
    }

    fn resting(model: &UpgradesModel, layout: &UpgradesLayout, _: &UpgradesState) -> Option<UpgradesTarget> {
        [UpgradesTarget::Lead, UpgradesTarget::Latest].into_iter().find(|target| tooltip(model, layout, target).is_some_and(|tip| tip.adds()))
    }
}

fn words(text: &TextValue) -> String {
    marks::text_of(text).drawn
}

fn fact(subject: &str, fact: String, shown: Shown) -> Drawn {
    Drawn { subject: subject.into(), fact, shown }
}

pub fn drawn(model: &UpgradesModel) -> Vec<Drawn> {
    let tree = &model.tree.0;
    let mut all = vec![fact("lead", words(&tree.lead.name), Shown::of(marks::text_of(&tree.lead.name).look))];
    for f in &tree.lead.figures {
        let printed = marks::printed(&f.value, &f.format);
        all.push(fact("lead", format!("{} {}", printed.drawn, f.label), Shown::of(printed.look)));
    }
    let Ok(branches) = &tree.branches else { return all };
    for b in branches {
        for u in &b.upgrades {
            let held = marks::count(&layout::held_value(u));
            all.push(fact(&format!("{}/{}", b.key, u.key), format!("{} {} / {}", words(&u.name), held.drawn, u.levels), Shown::of(held.look)));
        }
    }
    all
}

fn date(value: &Value) -> TipValue {
    let Some(hour) = value.measured().and_then(|h| i32::try_from(h.trunc()).ok()) else {
        return TipValue::of(&marks::count(value));
    };
    let day = widget_core::date::format_day(hour);
    match value {
        Value::Partial { reason, .. } => TipValue::Partial { figure: format!("By {day}"), reason: reason.clone(), bound: Bound::Partial },
        _ => TipValue::Figure(day),
    }
}

fn level_rows(upgrade: &Upgrade) -> Vec<TipRow> {
    let levels = match &upgrade.held {
        Held::Levels(levels) => levels,
        Held::NotRecorded(why) => return vec![TipRow::new(LEVEL, TipValue::NotRecorded(why.clone()))],
    };
    if upgrade.levels <= 1 {
        return match levels.first() {
            Some(reached) => vec![TipRow::new(ACQUIRED, date(reached))],
            None => Vec::new(),
        };
    }
    let mut rows = vec![TipRow::new(LEVEL, TipValue::Figure(format!("{} / {}", levels.len(), upgrade.levels))).strong()];
    for (index, reached) in levels.iter().enumerate() {
        rows.push(TipRow { indent: true, ..TipRow::new(format!("{LEVEL} {}", index + 1), date(reached)) });
    }
    if let Some(level) = upgrade.work.as_ref().and_then(|w| w.target()).filter(|&n| n as usize > levels.len() && n <= upgrade.levels) {
        rows.push(TipRow { indent: true, ..TipRow::new(format!("{LEVEL} {level}"), TipValue::Text(IN_PROGRESS.to_owned())) });
    }
    rows
}

fn work_rows(upgrade: &Upgrade) -> Vec<TipRow> {
    let Some(work) = &upgrade.work else { return Vec::new() };
    let whole = |v: &Value| v.exact().map(|f| widget_core::Fixed::integer(f.trunc())).map_or_else(|| v.clone(), Value::known);
    let done = marks::count(&whole(&work.done));
    let cost = marks::count(&work.cost);
    let progress = if done.look.is_missing() {
        TipValue::of(&done)
    } else if cost.look.is_missing() {
        TipValue::of(&cost)
    } else {
        TipValue::Figure(format!("{} / {} {}", done.drawn, cost.drawn, work.unit))
    };
    let left = marks::count(&work.left);
    let left = if left.look.is_missing() { TipValue::of(&left) } else { TipValue::Figure(format!("{} {}", left.drawn, work.unit)) };
    vec![TipRow { divider: true, ..TipRow::new(PROGRESS, progress) }, TipRow::new(LEFT, left), TipRow::new(STARTED, date(&work.started))]
}

fn sub(branch: &Branch, upgrade: &Upgrade, created: bool) -> String {
    let name = words(&branch.name);
    if upgrade.work.is_some() && created {
        format!("{name} \u{b7} {IN_PROGRESS}")
    } else if upgrade.held.count() == Some(0) {
        format!("{name} \u{b7} {NOT_UPGRADED}")
    } else {
        name
    }
}

fn upgrade_tip(model: &UpgradesModel, branch: &Branch, upgrade: &Upgrade, anchor: Rect) -> Tooltip {
    let created = model.tree.0.lead.status.is_none();
    let mut rows = level_rows(upgrade);
    if created {
        rows.extend(work_rows(upgrade));
    }
    if let Some(why) = &model.tree.0.lead.work {
        rows.push(TipRow { divider: !rows.is_empty(), ..TipRow::new(marks::WORK_NOT_RECORDED, TipValue::NotRecorded(why.clone())) });
    }
    Tooltip::new(words(&upgrade.name), Some(model.hour), rows, anchor).art(upgrade.art.clone()).sub(Some(sub(branch, upgrade, created))).shown_at(model.hour)
}

pub fn tooltip(model: &UpgradesModel, l: &UpgradesLayout, target: &UpgradesTarget) -> Option<Tooltip> {
    let tree = &model.tree.0;
    let lead = &tree.lead;
    match target {
        UpgradesTarget::Lead => {
            let mut rows: Vec<TipRow> = lead.status.iter().map(|s| TipRow::new("Agency", TipValue::of(&marks::text_of(s))).about(widget_core::tooltip::Of::field(marks::FACT_STATUS))).collect();
            for f in &lead.figures {
                let printed = marks::printed(&f.value, &f.format);
                let value = match f.of.as_ref().map(|of| marks::printed(of, &f.format)) {
                    Some(of) if !printed.look.is_missing() && !of.look.is_missing() => TipValue::Figure(format!("{} / {}", printed.drawn, of.drawn)),
                    _ => TipValue::of(&printed),
                };
                rows.push(TipRow::new(f.label.to_string(), value).about(widget_core::tooltip::Of::field(marks::FACT_FIGURE).part(f.label.to_string())));
            }
            if let Ok(branches) = &tree.branches {
                let (held, of) = marks::all_totals(branches);
                let held = marks::count(&held);
                rows.push(TipRow::new(UPGRADES, if held.look.is_missing() { TipValue::of(&held) } else { TipValue::Figure(format!("{} / {}", held.drawn, marks::count(&of).drawn)) }).about(widget_core::tooltip::Of::field(marks::FACT_UPGRADES)));
            }
            if let Some(why) = lead.work.as_ref().filter(|_| l.size != Size::Wide) {
                rows.push(TipRow::new(marks::WORK_NOT_RECORDED, TipValue::NotRecorded(why.clone())));
            }
            let tip = Tooltip::new(words(&lead.name), Some(model.hour), rows, l.placed(l.lead)).art(lead.flag.clone()).sub(Some(words(&lead.sub))).shown_at(model.hour);
            Some(tip.beyond(&l.lead_text.said))
        }
        UpgradesTarget::Latest => {
            let at = l.latest?;
            let branch = tree.branches.as_ref().ok()?.get(at.branch)?;
            let upgrade = branch.upgrades.get(at.upgrade)?;
            Some(upgrade_tip(model, branch, upgrade, l.placed(l.lead)).beyond(&l.lead_text.said))
        }
        UpgradesTarget::Branch(key) => {
            let branches = tree.branches.as_ref().ok()?;
            let b = branches.iter().position(|b| &b.key == key)?;
            let branch = &branches[b];
            let row = l.rows.iter().find(|r| r.branch == b)?;
            let rows = branch
                .upgrades
                .iter()
                .map(|u| {
                    let held = marks::count(&layout::held_value(u));
                    TipRow::new(words(&u.name), if held.look.is_missing() { TipValue::of(&held) } else { TipValue::Figure(format!("{} / {}", held.drawn, u.levels)) })
                })
                .collect();
            Some(Tooltip::new(words(&branch.name), Some(model.hour), rows, l.placed(row.label)).sub(Some(words(&lead.sub))).shown_at(model.hour))
        }
        UpgradesTarget::Upgrade(branch, upgrade) => {
            let (_, slot) = l.slot(branch, upgrade, model)?;
            let branches = tree.branches.as_ref().ok()?;
            let b = branches.iter().find(|b| &b.key == branch)?;
            let u = b.upgrades.iter().find(|u| &u.key == upgrade)?;
            Some(upgrade_tip(model, b, u, l.placed(slot.art)))
        }
    }
}
