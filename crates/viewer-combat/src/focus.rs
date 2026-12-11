use super::{
    find_view::Control as FindControl,
    minimap::Control as MinimapControl,
    picker::{Control, Placed, TOGGLES, pane_of},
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
        Control::Slot(slot) => *slot,
        Control::All => usize::MAX,
        Control::Toggle(name) => TOGGLES.iter().position(|held| held == name).unwrap_or(usize::MAX),
        Control::Minimap(MinimapControl::Handle) => 0,
        Control::Minimap(MinimapControl::OffensivePing) => 1,
        Control::Minimap(_) => 2,
        Control::SlotEntry(slot) => *slot,
        Control::Default => usize::MAX,
        Control::Find(FindControl::Result(index)) => *index,
        Control::Find(FindControl::Find) => 0,
        Control::Find(FindControl::Home) => 1,
        Control::Find(FindControl::Back) => 2,
        _ => 0,
    }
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
    fixed.sort_by_key(|stop| (stop.group, rank_of(stop)));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(control: Control) -> Placed {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let at = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as f32;
        let window = matches!(control, Control::Window | Control::Find(FindControl::Window));
        Placed::new(if window { [-1.0, 0.0, 1.0, 1.0] } else { [at * 20.0, 0.0, 10.0, 10.0] }, control)
    }

    fn dimmed(control: Control) -> Placed {
        let mut placed = placed(control);
        placed.disabled = true;
        placed
    }

    fn names(stops: &[Stop]) -> Vec<String> {
        stops.iter().map(|stop| stop.name.clone()).collect()
    }

    fn named(control: &Control) -> String {
        format!("{control:?}")
    }

    #[test]
    fn tab_walks_the_cluster_then_the_open_panes_from_the_top_and_arrows_move_within_a_group() {
        let cluster = [
            placed(Control::Minimap(MinimapControl::World)),
            placed(Control::Minimap(MinimapControl::Handle)),
            placed(Control::All),
            placed(Control::FindView),
            placed(Control::Toggle("button_fog")),
            placed(Control::Toggle("day_night_toggle")),
            placed(Control::Slot(1)),
            placed(Control::Slot(0)),
            dimmed(Control::Slot(2)),
        ];
        let hidden = placed(Control::SlotEntry(4));
        let list = [hidden.clone(), placed(Control::Window), placed(Control::Entry("states".into())), Placed::new(hidden.rect, Control::Entry("supply".into()))];
        let find = [placed(Control::Find(FindControl::Window)), placed(Control::Find(FindControl::Home)), placed(Control::Find(FindControl::Field)), placed(Control::Find(FindControl::Result(0)))];
        let window = [WindowTarget { key: CLOSE.into(), path: String::new(), rect: [0.0; 4], name: "Close".into() }];
        let every: Vec<Placed> = cluster.iter().chain(&list).chain(&find).cloned().collect();
        let mut stack = Stack::default();
        stack.settle(|pane| pane == Pane::Modes);
        stack.settle(|_| true);
        stack.raise(Pane::Find);
        let stops = order(&every, &window, &stack, named);
        assert_eq!(
            names(&stops),
            ["Slot(0)", "Slot(1)", "Slot(2)", "All", "Toggle(\"day_night_toggle\")", "Toggle(\"button_fog\")", "Minimap(Handle)", "FindView", "Find(Field)", "Find(Result(0))", "Find(Home)", "Close", "Entry(\"states\")", "Entry(\"supply\")"],
            "the mode cluster, its options, the minimap handle and Find, then the panes from the top down; the windows' own backgrounds and a slot row the list covers are no stops"
        );
        let mut focus = Focus::default();
        let target = |focus: &Focus| focus.stop(&stops).map(|stop| stop.name.clone());
        let close = stops.iter().find(|stop| stop.target == Target::Window(CLOSE.into())).unwrap();
        assert_eq!((close.name.as_str(), close.shortcut.as_deref()), ("Close", Some("Escape")), "a window's close is named for what it does, with its key");
        assert_eq!(focus.key(&stops, Key::Next), (false, None), "arrows belong to the map's camera until a control is focused");
        assert_eq!(focus.key(&stops, Key::Tab), (true, None));
        assert_eq!(target(&focus).as_deref(), Some("Slot(0)"));
        focus.key(&stops, Key::Next);
        focus.key(&stops, Key::Next);
        focus.key(&stops, Key::Next);
        assert_eq!(target(&focus).as_deref(), Some("All"), "arrows walk the mode buttons");
        focus.key(&stops, Key::Next);
        assert_eq!(target(&focus).as_deref(), Some("All"), "and stop at the group's end");
        focus.key(&stops, Key::Tab);
        assert_eq!(target(&focus).as_deref(), Some("Toggle(\"day_night_toggle\")"), "Tab moves to the next group");
        focus.key(&stops, Key::BackTab);
        assert_eq!(target(&focus).as_deref(), Some("Slot(0)"), "Shift+Tab goes back to the start of the group before");
        focus.key(&stops, Key::BackTab);
        assert_eq!(focus.focused(), None, "and from the first group back to the map itself");
        assert_eq!(focus.key(&stops, Key::BackTab), (false, None), "then out to the app's chrome");
        focus.enter(&stops, true);
        assert_eq!(target(&focus).as_deref(), Some("Entry(\"states\")"), "Shift+Tab into the map lands on its last group");
        assert_eq!(focus.key(&stops, Key::Tab), (false, None), "Tab after the last stop hands the keys back to the chrome");
        assert_eq!(focus.focused(), None);
    }

    #[test]
    fn an_unavailable_control_keeps_its_place_in_the_order_and_is_not_pressed() {
        let cluster = [placed(Control::Slot(0)), dimmed(Control::Slot(1)), placed(Control::Slot(2)), dimmed(Control::Toggle("button_radar"))];
        let stops = order(&cluster, &[], &Stack::default(), named);
        assert_eq!(names(&stops), ["Slot(0)", "Slot(1)", "Slot(2)", "Toggle(\"button_radar\")"], "a dimmed mode or switch is still a stop, so its state can be found");
        let mut focus = Focus::default();
        focus.focus(Some(Target::Picker(Control::Slot(0))));
        focus.key(&stops, Key::Next);
        assert_eq!(focus.focused(), Some(&Target::Picker(Control::Slot(1))), "arrows reach it");
        assert_eq!(focus.key(&stops, Key::Activate), (true, None), "Enter does nothing, as a click on it does nothing");
        assert_eq!(focus.key(&stops, Key::Secondary), (true, None));
    }

    #[test]
    fn a_pane_opened_by_keys_takes_focus_and_escape_closes_it_and_gives_focus_back_to_its_opener() {
        let cluster = vec![placed(Control::Slot(4)), placed(Control::All), placed(Control::FindView)];
        let mut stack = Stack::default();
        let stops = order(&cluster, &[], &stack, named);
        let mut focus = Focus::default();
        focus.focus(Some(Target::Picker(Control::All)));
        assert_eq!(focus.key(&stops, Key::Activate), (true, Some(Act::Press(Target::Picker(Control::All), false))), "Enter presses what a click would");
        stack.settle(|pane| pane == Pane::Modes);
        let open: Vec<Placed> = cluster.iter().cloned().chain([placed(Control::Window), placed(Control::Entry("states".into()))]).collect();
        let stops = order(&open, &[], &stack, named);
        focus.settle(&stops);
        assert_eq!(focus.focused(), Some(&Target::Picker(Control::Entry("states".into()))), "the list opened by Enter takes focus on its first row");
        assert_eq!(focus.key(&stops, Key::Escape), (true, Some(Act::Close(Pane::Modes))));
        assert_eq!(focus.focused(), Some(&Target::Picker(Control::All)), "Escape gives focus back to All Map Modes");
        focus.focus(Some(Target::Picker(Control::Slot(4))));
        assert_eq!(focus.key(&stops, Key::Secondary), (true, Some(Act::Press(Target::Picker(Control::Slot(4)), true))), "Shift+F10 opens a slot's assignment as a right click does");
        focus.focus(Some(Target::Picker(Control::FindView)));
        assert_eq!(focus.key(&stops, Key::Secondary), (true, None), "a control with no secondary action ignores it");
        assert_eq!(focus.key(&stops, Key::Activate), (true, Some(Act::Press(Target::Picker(Control::FindView), false))));
        focus.settle(&stops);
        stack.settle(|pane| pane == Pane::Find);
        let found: Vec<Placed> = cluster.iter().cloned().chain([placed(Control::Find(FindControl::Field)), placed(Control::Find(FindControl::Home))]).collect();
        let stops = order(&found, &[], &stack, named);
        focus.settle(&stops);
        assert_eq!(focus.focused(), Some(&Target::Picker(Control::Find(FindControl::Field))));
        focus.key(&stops, Key::Tab);
        stack.settle(|_| false);
        let stops = order(&cluster, &[], &stack, named);
        focus.settle(&stops);
        assert_eq!(focus.focused(), Some(&Target::Picker(Control::FindView)), "Find closed by Go Home or a pointer still gives focus back to its opener");
        focus.key(&stops, Key::Escape);
        assert_eq!(focus.focused(), None, "Escape on the cluster leaves the map's controls for the map itself");
    }
}
