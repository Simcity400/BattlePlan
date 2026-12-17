use super::{
    find_view::Control as FindControl,
    minimap::Control as MinimapControl,
    picker::{Control, Placed, pane_of},
    stack::{Pane, Stack},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Picker(Control),
    Window(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Modes,
    Options,
    Minimap,
    FindButton,
    Slots,
    Entries,
    Field,
    Results,
    FindButtons,
    Window,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    Selected(bool),
    Toggled(bool),
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub target: Target,
    pub rect: [f32; 4],
    pub group: Group,
    pub pane: Option<Pane>,
    pub name: String,
    pub held: Option<Held>,
    pub shortcut: Option<String>,
}

impl Stop {
    pub fn unavailable(&self) -> bool {
        matches!(self.held, Some(Held::Unavailable(_)))
    }
}

pub const CLOSE: &str = "close";

#[derive(Clone, Debug, PartialEq)]
pub struct WindowTarget {
    pub key: String,
    pub path: String,
    pub rect: [f32; 4],
    pub name: String,
}

fn group(control: &Control) -> Option<Group> {
    Some(match control {
        Control::Slot(_) | Control::All => Group::Modes,
        Control::Toggle(_) => Group::Options,
        Control::Minimap(MinimapControl::World) => return None,
        Control::Minimap(_) => Group::Minimap,
        Control::FindView => Group::FindButton,
        Control::SlotEntry(_) | Control::Default => Group::Slots,
        Control::Entry(_) => Group::Entries,
        Control::Find(FindControl::Field) => Group::Field,
        Control::Find(FindControl::Result(_)) => Group::Results,
        Control::Find(FindControl::Find | FindControl::Home | FindControl::Back) => Group::FindButtons,
        Control::Find(FindControl::Window) | Control::Window => return None,
    })
}

fn rank(control: &Control) -> usize {
    match control {
        Control::All => 0,
        Control::Slot(slot) => slot + 1,
        Control::SlotEntry(slot) => *slot,
        Control::Default => usize::MAX,
        Control::Find(FindControl::Result(index)) => *index,
        Control::Find(FindControl::Find) => 0,
        Control::Find(FindControl::Home) => 1,
        Control::Find(FindControl::Back) => 2,
        _ => 0,
    }
}

fn reading(rects: &[[f32; 4]]) -> Vec<Reading> {
    let mut by_top: Vec<usize> = (0..rects.len()).collect();
    by_top.sort_by(|&a, &b| rects[a][1].total_cmp(&rects[b][1]).then(rects[a][0].total_cmp(&rects[b][0])));
    let mut keys = vec![(0, 0.0, 0.0); rects.len()];
    let (mut line, mut bottom) = (0, f32::NEG_INFINITY);
    for index in by_top {
        let [x, y, _, h] = rects[index];
        if y + h / 2.0 >= bottom {
            line += 1;
            bottom = y + h;
        }
        keys[index] = (line, x, y);
    }
    keys
}

type Reading = (usize, f32, f32);

fn before(a: &Reading, b: &Reading) -> std::cmp::Ordering {
    a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2))
}

fn in_reading_order(stops: Vec<Stop>, rank_of: impl Fn(&Stop) -> usize) -> Vec<Stop> {
    let rects = |members: &[usize]| members.iter().map(|&index| stops[index].rect).collect::<Vec<_>>();
    let every: Vec<usize> = (0..stops.len()).collect();
    let mut starts: Vec<(Group, Reading)> = Vec::new();
    for (index, key) in reading(&rects(&every)).into_iter().enumerate() {
        match starts.iter_mut().find(|(group, _)| *group == stops[index].group) {
            Some((_, start)) => {
                if before(&key, start).is_lt() {
                    *start = key;
                }
            }
            None => starts.push((stops[index].group, key)),
        }
    }
    starts.sort_by(|a, b| before(&a.1, &b.1));
    let mut keys: Vec<(usize, Reading)> = vec![(0, (0, 0.0, 0.0)); stops.len()];
    for (place, (group, _)) in starts.iter().enumerate() {
        let members: Vec<usize> = every.iter().copied().filter(|&index| stops[index].group == *group).collect();
        let within = if *group == Group::Modes {
            members.iter().map(|&index| (rank_of(&stops[index]), 0.0, 0.0)).collect()
        } else {
            reading(&rects(&members))
        };
        for (index, key) in members.into_iter().zip(within) {
            keys[index] = (place, key);
        }
    }
    let mut keyed: Vec<((usize, Reading), Stop)> = keys.into_iter().zip(stops).collect();
    keyed.sort_by(|a, b| a.0.0.cmp(&b.0.0).then(before(&a.0.1, &b.0.1)));
    keyed.into_iter().map(|(_, stop)| stop).collect()
}

pub fn order(placed: &[Placed], window: &[WindowTarget], stack: &Stack, name: impl Fn(&Control) -> String) -> Vec<Stop> {
    let placed_above = |index: usize| placed[index + 1..].iter();
    let mut fixed = Vec::new();
    let mut panes: Vec<(Pane, Vec<Stop>)> = Vec::new();
    for (index, placed) in placed.iter().enumerate() {
        let Some(group) = group(&placed.control) else { continue };
        let [x, y, w, h] = placed.rect;
        let centre = [x + w / 2.0, y + h / 2.0];
        if placed_above(index).any(|above: &Placed| above.contains(centre)) {
            continue;
        }
        let target = Target::Picker(placed.control.clone());
        if fixed.iter().chain(panes.iter().flat_map(|(_, stops)| stops)).any(|stop: &Stop| stop.target == target) {
            continue;
        }
        let held = placed.disabled.then(|| Held::Unavailable(String::new()));
        let stop = Stop { target, rect: placed.rect, group, pane: pane_of(&placed.control), name: name(&placed.control), held, shortcut: None };
        match stop.pane {
            None => fixed.push(stop),
            Some(pane) => match panes.iter_mut().find(|(held, _)| *held == pane) {
                Some((_, stops)) => stops.push(stop),
                None => panes.push((pane, vec![stop])),
            },
        }
    }
    let rank_of = |stop: &Stop| match &stop.target {
        Target::Picker(control) => rank(control),
        Target::Window(_) => 0,
    };
    let fixed = in_reading_order(fixed, rank_of);
    if !window.is_empty() {
        panes.push((Pane::Window, window.iter().map(|target| Stop {
            target: Target::Window(target.key.clone()),
            rect: target.rect,
            group: Group::Window,
            pane: Some(Pane::Window),
            name: target.name.clone(),
            held: None,
            shortcut: (target.key == CLOSE).then(|| "Escape".to_owned()),
        }).collect()));
    }
    for (_, stops) in &mut panes {
        stops.sort_by_key(|stop| (stop.group, rank_of(stop)));
    }
    let mut out = fixed;
    for pane in stack.order().iter().rev() {
        if let Some((_, stops)) = panes.iter_mut().find(|(held, _)| held == pane) {
            out.append(stops);
        }
    }
    out.extend(panes.into_iter().flat_map(|(_, stops)| stops));
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tab,
    BackTab,
    Next,
    Previous,
    First,
    Last,
    Activate,
    Secondary,
    Escape,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Press(Target, bool),
    Close(Pane),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Focus {
    focused: Option<Target>,
    openers: Vec<(Pane, Target)>,
    pending: Option<Pane>,
    shown: Vec<Pane>,
}

fn opens(target: &Target, secondary: bool) -> Option<Pane> {
    match target {
        Target::Picker(Control::All) => Some(Pane::Modes),
        Target::Picker(Control::Slot(_)) if secondary => Some(Pane::Modes),
        Target::Picker(Control::FindView) => Some(Pane::Find),
        _ => None,
    }
}

impl Focus {
    pub fn focused(&self) -> Option<&Target> {
        self.focused.as_ref()
    }

    pub fn stop<'a>(&self, stops: &'a [Stop]) -> Option<&'a Stop> {
        let focused = self.focused.as_ref()?;
        stops.iter().find(|stop| stop.target == *focused)
    }

    pub fn focus(&mut self, target: Option<Target>) {
        self.focused = target;
    }

    pub fn enter(&mut self, stops: &[Stop], back: bool) {
        self.focused = None;
        if back && let Some(last) = stops.last() {
            let start = stops.iter().position(|stop| stop.group == last.group && stop.pane == last.pane).unwrap_or(stops.len() - 1);
            self.focused = Some(stops[start].target.clone());
        }
    }

    pub fn settle(&mut self, stops: &[Stop]) {
        let shown: Vec<Pane> = stops.iter().filter_map(|stop| stop.pane).fold(Vec::new(), |mut panes, pane| {
            if !panes.contains(&pane) {
                panes.push(pane);
            }
            panes
        });
        if let Some(pane) = self.pending
            && let Some(first) = stops.iter().find(|stop| stop.pane == Some(pane))
        {
            self.focused = Some(first.target.clone());
            self.pending = None;
        }
        if let Some(focused) = &self.focused
            && !stops.iter().any(|stop| stop.target == *focused)
        {
            let gone = self.shown.iter().find(|pane| !shown.contains(pane)).copied();
            self.focused = gone.and_then(|pane| self.opener(pane)).filter(|opener| stops.iter().any(|stop| stop.target == *opener));
        }
        self.openers.retain(|(pane, _)| shown.contains(pane) || self.pending == Some(*pane));
        self.shown = shown;
    }

    fn opener(&self, pane: Pane) -> Option<Target> {
        self.openers.iter().find(|(held, _)| *held == pane).map(|(_, opener)| opener.clone())
    }

    pub fn key(&mut self, stops: &[Stop], key: Key) -> (bool, Option<Act>) {
        let at = self.focused.as_ref().and_then(|focused| stops.iter().position(|stop| stop.target == *focused));
        let Some(at) = at else {
            self.focused = None;
            return match key {
                Key::Tab if !stops.is_empty() => {
                    self.focused = Some(stops[0].target.clone());
                    (true, None)
                }
                _ => (false, None),
            };
        };
        let group = stops[at].group;
        let in_group: Vec<usize> = (0..stops.len()).filter(|&index| stops[index].group == group && stops[index].pane == stops[at].pane).collect();
        let place = in_group.iter().position(|&index| index == at).unwrap_or(0);
        let mut go = |index: usize| self.focused = Some(stops[index].target.clone());
        match key {
            Key::Tab => match (at + 1..stops.len()).find(|&index| stops[index].group != group || stops[index].pane != stops[at].pane) {
                Some(next) => go(next),
                None => {
                    self.focused = None;
                    return (false, None);
                }
            },
            Key::BackTab => {
                let first = in_group[0];
                match first.checked_sub(1) {
                    Some(before) => {
                        let start = (0..=before).rev().take_while(|&index| stops[index].group == stops[before].group && stops[index].pane == stops[before].pane).last().unwrap_or(before);
                        go(start);
                    }
                    None => self.focused = None,
                }
            }
            Key::Next => go(in_group[(place + 1).min(in_group.len() - 1)]),
            Key::Previous => go(in_group[place.saturating_sub(1)]),
            Key::First => go(in_group[0]),
            Key::Last => go(in_group[in_group.len() - 1]),
            Key::Activate | Key::Secondary => {
                if stops[at].unavailable() {
                    return (true, None);
                }
                let secondary = key == Key::Secondary;
                if secondary && !matches!(stops[at].target, Target::Picker(Control::Slot(_))) {
                    return (true, None);
                }
                let target = stops[at].target.clone();
                if let Some(pane) = opens(&target, secondary) {
                    self.pending = Some(pane);
                    self.openers.retain(|(held, _)| *held != pane);
                    self.openers.push((pane, target.clone()));
                }
                return (true, Some(Act::Press(target, secondary)));
            }
            Key::Escape => {
                return match stops[at].pane {
                    Some(pane) => {
                        self.focused = self.opener(pane);
                        (true, Some(Act::Close(pane)))
                    }
                    None => {
                        self.focused = None;
                        (true, None)
                    }
                };
            }
        }
        (true, None)
    }
}
