use std::sync::Arc;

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
