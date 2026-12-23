use widget_core::{TipRow, Tooltip};

fn summary_lines(tip: &Tooltip, most: usize, listed: usize) -> Vec<TipRow> {
    if tip.names_all {
        return tip.rows.clone();
    }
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
    let count = cut.iter().filter(|row| !parents || !row.indent).map(TipRow::stands_for).sum();
    lines[last] = TipRow { indent: lines[last].indent && run, ..TipRow::rest(count) };
    lines.truncate(last + 1);
    lines
}

pub(super) fn card_lines(tip: &Tooltip, most: usize, listed: usize) -> Vec<TipRow> {
    let mut lines = summary_lines(tip, most, listed);
    lines.retain(|row| !row.label.trim().is_empty() || !row.value.printed().0.trim().is_empty() || tip.row_hour(row).is_some());
    if lines.iter().all(|row| row.indent) {
        lines.iter_mut().for_each(|row| row.indent = false);
    }
    if let Some(first) = lines.iter_mut().find(|row| row.swatch.is_some()) {
        first.divider = true;
    }
    lines
}
