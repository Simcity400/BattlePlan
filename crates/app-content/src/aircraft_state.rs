pub use app_base::aircraft_state::*;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use aircraft_catalogue::{CatalogueIndex, DesignRows, PresentationInput, PresentedCatalogue, RecordedDesigns, RecordingIndex};
use recording::{At, Cell, Choices, ColumnId, Field, Hour, Key, Keys, Moves, Scalar, Standing, Standings, Stood};
use playback_reader::Campaign;

const CANCELLED: &str = "Aircraft catalogue cancelled";

pub fn load_catalogue(
    recorded: &dyn Campaign,
    revision: &str,
    game: &Path,
    user: &Path,
    cache_dir: &Path,
    cached_recording: Option<Arc<RecordingIndex>>,
    cancel: &AtomicBool,
) -> Result<LoadedCatalogue, String> {
    load_picker_catalogue(recorded, revision, game, user, cache_dir, cached_recording, false, cancel)
}

#[expect(clippy::too_many_arguments, reason = "the worker verifies one recording and one installed game scope")]
pub fn load_picker_catalogue(
    recorded: &dyn Campaign,
    revision: &str,
    game: &Path,
    user: &Path,
    cache_dir: &Path,
    cached_recording: Option<Arc<RecordingIndex>>,
    include_installed: bool,
    cancel: &AtomicBool,
) -> Result<LoadedCatalogue, String> {
    app_base::pool::off_frame();
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.to_owned());
    }
    let content = crate::art::options(game, user, cache_dir);
    let (pack, played) = crate::art::play(recorded, &content);
    dashboard_base::facts::in_scope(pack.as_deref(), || {
        let catalogue = played
            .and_then(|played| {
                dashboard_base::catalogue::installed(played, recorded.identity(), recorded.sessions().iter().map(|session| &session.identity), &content).map_err(|error| error.to_string())
            })
            .map_err(|error| format!("Couldn’t read aircraft from the current game installation: {error}"))?;
        let loaded = presented(&catalogue, revision, cached_recording, || recorded_designs(recorded, revision, cancel), cancel)?;
        if !include_installed {
            return Ok(loaded);
        }
        let BuiltCatalogue::Presented(base) = &loaded.catalogue else { return Ok(loaded) };
        let Some(recording) = loaded.recording.as_ref() else { return Ok(loaded) };
        let expanded = installed_preview(base, recording, &catalogue, &content.options, cancel)?;
        Ok(LoadedCatalogue { recording: loaded.recording, catalogue: BuiltCatalogue::Expanded(Arc::new(expanded)) })
    })
}

fn installed_preview(
    base: &PresentedCatalogue,
    recording: &RecordingIndex,
    catalogue: &dashboard_base::catalogue::Catalogue,
    options: &content_reader_layers::ResolveOptions,
    cancel: &AtomicBool,
) -> Result<CatalogueIndex, String> {
    use content_reader_layers::content::visual::{self, Choice};
    use aircraft_catalogue::{Origin, Refusal, RefusalKind};
    let mods = visual::installed(options, cancel).map_err(|error| format!("Couldn't list installed mods: {error}"))?;
    let mut entries: Vec<_> = base.entries().cloned().collect();
    let mut origins = base.origins().to_vec();
    let mut warnings = base.warnings().to_vec();
    let replay_ids: BTreeSet<_> = base.origins().iter().filter_map(|origin| match origin {
        Origin::Mod { id, .. } => Some(id.as_str()),
        _ => None,
    }).collect();
    for item in mods {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.to_owned());
        }
        if item.problem.is_some() || replay_ids.contains(item.recorded_id.as_str()) || replay_ids.contains(item.id.as_str()) {
            continue;
        }
        let choice = Choice { id: item.id, name: item.name };
        let id = format!("visual:{}", choice.id);
        let (scoped, plan) = match visual::mount_aircraft_catalogue(&catalogue.content.layers, options, &choice, &[], cancel) {
            Ok(scoped) => scoped,
            Err(error) if cancel.load(Ordering::Acquire) => return Err(error.to_string()),
            Err(error) => {
                warnings.push(format!("Couldn't read {}: {error}", choice.name));
                continue;
            }
        };
        if plan.order.is_empty() {
            warnings.extend(plan.warnings);
            continue;
        }
        let input = PresentationInput {
            layers: &scoped,
            localisation: Some(&catalogue.localisation),
            language: &catalogue.recorded_language,
            visual_mods: &[],
            visual_revision: &plan.revision,
            visual_warnings: &plan.warnings,
        };
        let rows = match aircraft_catalogue::installed_entries(recording, &input, &id, cancel) {
            Ok(rows) => rows,
            Err(error) if cancel.load(Ordering::Acquire) => return Err(error.to_string()),
            Err(error) => {
                warnings.push(format!("Couldn't read aircraft from {}: {error}", choice.name));
                continue;
            }
        };
        for mut entry in rows {
            if let Some(origin) = entry.origin.clone() {
                origins.push(origin);
            }
            if entry.refusal.is_none() {
                entry.refusal = Some(Refusal { kind: RefusalKind::OutsideReplay, reason: "This installed model’s mod is outside the recording’s stack.".into() });
            }
            entries.push(entry);
        }
    }
    Ok(CatalogueIndex::new(base.version().clone(), entries, origins, warnings))
}

fn presented(
    catalogue: &dashboard_base::catalogue::Catalogue,
    revision: &str,
    cached_recording: Option<Arc<RecordingIndex>>,
    designs: impl FnOnce() -> std::io::Result<RecordedDesigns>,
    cancel: &AtomicBool,
) -> Result<LoadedCatalogue, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.to_owned());
    }
    let base_layers = catalogue.content.layers.without_overlays().unwrap_or_else(|| catalogue.content.layers.clone());
    let recorded_stack_key = base_layers.art_stack_key();
    let recording = match cached_recording {
        Some(held) if held.recording_revision() == revision && held.recorded_stack_key() == recorded_stack_key => held,
        _ => {
            let designs = designs().map_err(|error| format!("Couldn’t read aircraft from the recording: {error}"))?;
            Arc::new(RecordingIndex::build(designs, &catalogue.content.layers, Some(&catalogue.localisation)))
        }
    };
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.to_owned());
    }
    let input = PresentationInput {
        layers: &catalogue.content.layers,
        localisation: Some(&catalogue.localisation),
        language: &catalogue.recorded_language,
        visual_mods: &[],
        visual_revision: "",
        visual_warnings: &catalogue.warnings,
    };
    let presented = Arc::new(PresentedCatalogue::build(&recording, &input));
    Ok(LoadedCatalogue::from_presented(recording, presented))
}

fn design_column(table: replay_data::rows::TableId, name: &str) -> Result<ColumnId, String> {
    let at = u16::try_from(dataset::fold::column(table, name)).map_err(|_| format!("{table:?} has no {name} column this build reads"))?;
    Ok(ColumnId { table: recording::TableId::from(table), field: Field::Value(at) })
}

fn cell_bytes<'a>(cell: &'a Cell<'_>) -> Option<&'a [u8]> {
    match cell {
        Cell::Value(Scalar::Bytes(bytes)) => Some(bytes),
        _ => None,
    }
}

fn whole(standings: &Standings) -> Vec<(Hour, Hour)> {
    standings.runs.iter().filter(|run| matches!(run.stood, Stood::Held { standing: Standing::Complete, .. })).map(|run| (run.first, run.last)).collect()
}

fn both(left: &[(Hour, Hour)], right: &[(Hour, Hour)]) -> Vec<(Hour, Hour)> {
    let mut out = Vec::new();
    for &(first, last) in left {
        for &(other_first, other_last) in right {
            let (from, to) = (first.max(other_first), last.min(other_last));
            if from <= to {
                out.push((from, to));
            }
        }
    }
    out
}

fn recorded_designs(recorded: &dyn Campaign, revision: &str, cancel: &AtomicBool) -> std::io::Result<RecordedDesigns> {
    use replay_data::rows::TableId as Table;
    let cancelled = || std::io::Error::new(std::io::ErrorKind::Interrupted, CANCELLED);
    let refused = |refusal: recording::Refusal| std::io::Error::other(recording_facts::refused(refusal));
    let mods: BTreeMap<String, String> = recorded.identity().mods.iter().map(|recorded| (recorded.id.clone(), recorded.display_name.clone())).collect();
    let mut found = DesignRows::default();
    let columns = (|| Ok::<_, String>((design_column(Table::VariantDefinitions, "equipment_token")?, design_column(Table::VariantDefinitions, "explicit_entity")?, design_column(Table::LexicalTokens, "literal")?)))();
    let (equipment, entity, literal) = match columns {
        Ok(columns) => columns,
        Err(why) => return Ok(found.designs(revision.to_owned(), mods, &recorded.identity().language, vec![format!("Recorded designs were not read: {why}")])),
    };
    let read: Vec<ColumnId> = [Some(equipment), Some(entity), design_column(Table::VariantDefinitions, "display_name").ok(), design_column(Table::VariantDefinitions, "variant_name").ok()].into_iter().flatten().collect();
    let reader = recorded.reader();
    let generation = recording::Generation::new(0);
    for run in &reader.branches().runs {
        if cancel.load(Ordering::Acquire) {
            return Err(cancelled());
        }
        if run.last < run.first {
            continue;
        }
        let alone = Choices { parents: BTreeMap::from([(run.id, None)]) };
        let line = reader.line(u64::from(run.id.0), &alone).map_err(|refused| std::io::Error::other(refused.to_string()))?;
        let mut batch = reader.batch(&generation);
        let (variants, tokens) = (batch.standings(&line, equipment.table, run.first..=run.last), batch.standings(&line, literal.table, run.first..=run.last));
        let mut answers = batch.run(None);
        let variants = answers.take(variants).map_err(refused)?;
        let tokens = answers.take(tokens).map_err(refused)?;
        drop(answers);
        for (first, last) in both(&whole(&variants), &whole(&tokens)) {
            if cancel.load(Ordering::Acquire) {
                return Err(cancelled());
            }
            let at = |hour: Hour| At { revision: reader.revision(), line: line.id, hour };
            let mut batch = reader.batch(&generation);
            let starts: Vec<_> = read.iter().map(|&column| batch.column(&at(first), column, Keys::All)).collect();
            let moved: Vec<_> = read.iter().filter(|_| last > first).map(|&column| batch.moves(&at(first), &at(last), column)).collect();
            let named = batch.column(&at(last), literal, Keys::All);
            let mut answers = batch.run(None);
            let mut rows: HashMap<Key, Vec<Cell<'static>>> = HashMap::new();
            for (at, asked) in starts.into_iter().enumerate() {
                let start = answers.take(asked).map_err(refused)?;
                for (key, cell) in start.values.iter() {
                    rows.entry(key).or_insert_with(|| vec![Cell::Absent; read.len()])[at] = cell.into_owned();
                }
            }
            let mut changes: Vec<(Hour, usize, Key, Cell<'static>)> = Vec::new();
            for (at, asked) in moved.into_iter().enumerate() {
                match answers.take(asked).map_err(refused)? {
                    Moves::Set(set) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, at, key, cell))),
                    Moves::Whole(why) => return Err(std::io::Error::other(format!("Recorded designs were not read whole: the design table changed as a whole ({why:?}) inside hours {first} to {last}"))),
                }
            }
            let names: HashMap<Key, String> = answers
                .take(named)
                .map_err(refused)?
                .values
                .iter()
                .filter_map(|(key, cell)| Some((key, std::str::from_utf8(cell_bytes(&cell)?).ok()?.to_owned())))
                .collect();
            drop(answers);
            let mut note = |row: &[Cell<'static>]| {
                let [equipment, entity, labels @ ..] = row else { return };
                let Some(model) = cell_bytes(entity).filter(|bytes| !bytes.is_empty()) else { return };
                let kind = match equipment {
                    Cell::Value(scalar) => scalar.number().and_then(|number| u32::try_from(number).ok()).and_then(|token| names.get(&Key::from(token))).map_or("", String::as_str),
                    _ => "",
                };
                found.note(kind, model, labels.iter().filter_map(cell_bytes));
            };
            rows.values().for_each(|row| note(row));
            changes.sort_by_key(|change| change.0);
            for hour in changes.chunk_by(|left, right| left.0 == right.0) {
                let mut touched = Vec::with_capacity(hour.len());
                for (_, at, key, cell) in hour {
                    rows.entry(*key).or_insert_with(|| vec![Cell::Absent; read.len()])[*at] = cell.clone();
                    touched.push(*key);
                }
                touched.sort_unstable();
                touched.dedup();
                touched.iter().filter_map(|key| rows.get(key)).for_each(|row| note(row));
            }
        }
    }
    Ok(found.designs(revision.to_owned(), mods, &recorded.identity().language, Vec::new()))
}
