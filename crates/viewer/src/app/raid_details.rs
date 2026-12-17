
use std::sync::Arc;
use viewer_raids::map::raids::tooltips::Details;

pub(crate) type Shown = (Option<(u32, Arc<Details>)>, Option<u32>);

pub(crate) fn redraws(drawn: &Shown, now: &Shown) -> bool {
    let same_window = match (&drawn.0, &now.0) {
        (Some((one, a)), Some((two, b))) => one == two && Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    !same_window || drawn.1 != now.1
}

pub(crate) fn opens(open: Option<u32>, clicked: u32) -> bool {
    open != Some(clicked)
}
