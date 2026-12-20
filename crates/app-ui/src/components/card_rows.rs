use scene_style::ChromeStyle;
use widget_core::{TipRow, TipValue, Tooltip, tooltip::Listed};

fn summary_lines(tip: &Tooltip, most: usize, listed: usize) -> Vec<TipRow> {
    let mut lines = tip.listed(listed);
    let keep = most.max(1);
    if lines.len() <= keep {
        return lines;
    }
    let mut last = keep - 1;
    if last > 0 && !lines[last - 1].strong
        && let Some(at) = lines[last..].iter().position(|row| row.strong && !row.value.printed().0.is_empty())
    {
        let lit = lines.remove(last + at);
        lines.insert(last - 1, lit);
    }
    if last > 0 && lines[last].indent && !lines[last - 1].indent && lines[last - 1].value.printed().0.is_empty() {
        last -= 1;
    }
    let cut = &lines[last..];
    let joins = |a: &TipRow, b: &TipRow| {
        (a.indent && b.indent) || (!a.indent && !b.indent && !a.label.is_empty() && a.label == b.label)
    };
    let run = last > 0 && cut.iter().all(|row| joins(&lines[last - 1], row));
    let parents = cut.iter().any(|row| !row.indent);
    let named = |row: &TipRow| {
        if row.label.is_empty() || (run && !row.indent) { row.value.printed().0 } else { row.label.clone() }
    };
    let items = Listed::of(cut.iter().filter(|row| !parents || !row.indent).map(named));
    let label = if run && !lines[last].indent { lines[last].label.clone() } else { String::new() };
    lines[last] = TipRow { indent: lines[last].indent && run, ..TipRow::new(label, TipValue::List(items.capped(listed))) };
    lines.truncate(last + 1);
    lines
}

pub(super) fn card_lines(c: &ChromeStyle, tip: &Tooltip) -> Vec<TipRow> {
    let mut lines = summary_lines(tip, c.tooltip_rows_count as usize, c.tooltip_list_count as usize);
    lines.retain(|row| !row.label.trim().is_empty() || !row.value.printed().0.trim().is_empty() || tip.row_hour(row).is_some());
    if let Some(first) = lines.iter_mut().find(|row| row.swatch.is_some()) {
        first.divider = true;
    }
    lines
}
