use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{Key, Node, Rect, Role};

use crate::family::Intent;
use crate::out::Out;
use crate::paint::LegendEntry;

pub use widget_data::legend_toggle::*;

pub fn intent(hidden: &[Arc<str>], ids: &[Arc<str>], id: &str) -> Option<Intent> {
    if id == MORE_ID {
        return None;
    }
    toggled(hidden, ids, id).map(|keys| Intent::Rows { option: OPTION.into(), keys })
}

pub fn node(key: Key, rect: Rect, label: &str, id: &str, hidden: bool) -> Node {
    let button = Node::new(key, Role::Button, rect).name(label.to_owned());
    if is_more(id) {
        let state = if hidden { "Collapsed" } else { "Expanded" };
        return button.value(state, state);
    }
    let state = if hidden { HIDDEN } else { SHOWN };
    button.value(state, state).pressed(!hidden)
}

pub fn spoken(e: &LegendEntry) -> String {
    if e.folded.is_empty() {
        return e.label.clone();
    }
    let names = e.folded.iter().map(|row| row.label.as_str()).collect::<Vec<_>>();
    format!("{}: {}", e.label, names.join(", "))
}

pub fn ids(entries: &[LegendEntry]) -> Vec<Arc<str>> {
    entries.iter().flat_map(|e| e.id.iter().chain(&e.folded_ids)).filter(|id| !is_more(id)).cloned().collect()
}

pub fn targets<T: Hash + Clone>(out: &mut Out<T>, key: Key, entries: &[LegendEntry], places: &[Rect], target: impl Fn(Arc<str>) -> T) {
    for (e, rect) in entries.iter().zip(places) {
        let Some(id) = &e.id else { continue };
        out.area(target(id.clone()), *rect);
        out.node(node(key.child(&**id), *rect, &spoken(e), id, e.hidden));
    }
}

pub fn stops<T>(entries: &[LegendEntry], places: &[Rect], target: impl Fn(Arc<str>) -> T) -> Vec<(T, Rect)> {
    entries.iter().zip(places).filter_map(|(e, rect)| e.id.clone().map(|id| (target(id), *rect))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_legend_entry_hides_and_shows_its_data_and_the_last_one_shown_stays() {
        let ids: Vec<Arc<str>> = ["a", "b"].into_iter().map(Arc::from).collect();
        let hidden = toggled(&[], &ids, "a").unwrap();
        assert_eq!(hidden, [Arc::<str>::from("a")]);
        assert_eq!(toggled(&hidden, &ids, "b"), None, "the last entry shown cannot be hidden");
        assert!(!can_hide(&hidden, &ids, "b"));
        assert_eq!(toggled(&hidden, &ids, "a"), Some(Vec::new()), "clicking a hidden entry shows it again");
        let gone: Vec<Arc<str>> = vec![Arc::from("z")];
        assert_eq!(toggled(&gone, &ids, "a").map(|h| h.len()), Some(1 + 1), "an id this recording lacks is ignored, never counted as shown");
        assert_eq!(node(Key::of("k"), Rect::default(), "Snow", "snow", true).pressed, Some(false));
    }
}
