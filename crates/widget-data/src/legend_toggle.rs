use std::sync::Arc;

pub const OPTION: &str = "hidden";
pub const OTHER_ID: &str = "@other";
pub const MORE_ID: &str = "@more";
pub const SHOWN: &str = "Shown";
pub const HIDDEN: &str = "Hidden";
pub const MORE: &str = "More";
pub const FEWER: &str = "Fewer";

pub fn more_label(folded: usize) -> String {
    format!("+{folded} {MORE}")
}

pub fn is_more(id: &str) -> bool {
    id == MORE_ID
}

pub fn is_hidden(hidden: &[Arc<str>], id: &str) -> bool {
    hidden.iter().any(|h| &**h == id)
}

pub fn toggled(hidden: &[Arc<str>], id: &str) -> Vec<Arc<str>> {
    if is_hidden(hidden, id) {
        hidden.iter().filter(|h| &***h != id).cloned().collect()
    } else {
        hidden.iter().cloned().chain(std::iter::once(Arc::from(id))).collect()
    }
}
