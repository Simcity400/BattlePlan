
use super::{Class, Tooltip, line, refuse};
use crate::map::division_eta::{CounterQueries, CounterUnit};

fn first_rejection(
    members: &[u64],
    mut query: impl FnMut(u64, &mut String) -> Result<bool, String>,
) -> Result<String, String> {
    let mut text = String::new();
    for &handle in members {
        if !text.is_empty() {
            break;
        }
        let _ = query(handle, &mut text)?;
    }
    Ok(text)
}

pub(super) fn append(
    out: &mut Tooltip,
    class: Class,
    members: &[u64],
    target: u32,
    queries: &CounterQueries<'_>,
) -> Result<bool, String> {
    append_queried(out, class, members, |unit, text| {
        queries.selected_move_message(unit, target, text)
    })
}

fn append_queried(
    out: &mut Tooltip,
    class: Class,
    members: &[u64],
    mut query: impl FnMut(CounterUnit, &mut String) -> Result<bool, String>,
) -> Result<bool, String> {
    let message = first_rejection(members, |handle, text| {
        query(
            match class {
                Class::Army => CounterUnit::Division(handle),
                Class::Railway => CounterUnit::Railway(handle),
            },
            text,
        )
    });
    match message {
        Ok(text) => {
            let nonempty = !text.is_empty();
            if nonempty {
                line(
                    out,
                    "move rejection",
                    1,
                    Ok(format!("\u{11}R{text}\u{11}!")),
                );
            }
            Ok(nonempty)
        }
        Err(reason) => {
            refuse(out, "move rejection", reason.clone());
            Err(reason)
        }
    }
}
