use super::*;

pub fn balance(
    frame: &DecodedFrame,
    pack: &save::governance::Pack,
    report: &mut Report,
) -> io::Result<()> {
    let rows = complete::<tables::PowerBalanceModifierBreakdowns>(frame)?;
    let saved = pack.power_balances.as_deref().unwrap_or_default();
    let records: BTreeSet<_> = rows.iter().map(|r| r.record).collect();
    let expected: BTreeSet<_> = (0..saved.len()).map(|i| i as u32).collect();
    if records != expected {
        report.difference("PowerBalanceModifierBreakdowns records", records, expected);
    }
    for row in rows {
        if let Some(saved) = saved.get(row.record as usize) {
            let names: Vec<_> = row
                .sources
                .iter()
                .map(|name| content_reader_parser::parser::c_string(name))
                .collect();
            if names
                .iter()
                .zip(&row.sources)
                .any(|(saved, raw)| saved.len() != raw.len())
            {
                report.limitation("native text serialization ends at the first NUL; captured trailing bytes are not save-comparable", "PowerBalanceModifierBreakdowns");
            }
            let expected: Vec<_> = saved.modifiers.iter().map(Vec::as_slice).collect();
            if names != expected {
                report.difference(
                    format!("PowerBalanceModifierBreakdowns {} source order", row.record),
                    names,
                    expected,
                );
            }
        }
    }
    report.compared("PowerBalanceModifierBreakdowns", rows.len());
    report.limitation("the cached balance modifier trees are runtime-only: playback derives them from the ordered static modifier names the save writes, and `battleplan-cli dev derived` compares that derivation with native witness trees", "PowerBalanceModifierBreakdowns");
    Ok(())
}
