use std::sync::Arc;

use scene_marks::{Key, Node, Rect, Role};

use crate::family::Intent;

pub const OPTION: &str = "hidden";
pub const SHOWN: &str = "Shown";
pub const HIDDEN: &str = "Hidden";

pub fn is_hidden(hidden: &[Arc<str>], id: &str) -> bool {
    hidden.iter().any(|h| &**h == id)
}

pub fn can_hide(hidden: &[Arc<str>], ids: &[Arc<str>], id: &str) -> bool {
    is_hidden(hidden, id) || ids.iter().any(|other| &**other != id && !is_hidden(hidden, other))
}

pub fn toggled(hidden: &[Arc<str>], ids: &[Arc<str>], id: &str) -> Option<Vec<Arc<str>>> {
    if is_hidden(hidden, id) {
        return Some(hidden.iter().filter(|h| &***h != id).cloned().collect());
    }
    can_hide(hidden, ids, id).then(|| hidden.iter().cloned().chain(std::iter::once(Arc::from(id))).collect())
}

pub fn intent(hidden: &[Arc<str>], ids: &[Arc<str>], id: &str) -> Option<Intent> {
    toggled(hidden, ids, id).map(|keys| Intent::Rows { option: OPTION, keys })
}

pub fn node(key: Key, rect: Rect, label: &str, hidden: bool) -> Node {
    Node::new(key, Role::Button, rect).name(label.to_owned()).value(if hidden { HIDDEN } else { SHOWN }, if hidden { HIDDEN } else { SHOWN }).pressed(!hidden)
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
        assert!(node(Key::of("k"), Rect::default(), "Snow", true).pressed == Some(false));
    }
}
