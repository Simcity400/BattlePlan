use super::*;
use std::sync::Arc;

use engagement_fold::testing::{self, Step};
use recording_format::scan::column_at;
use recording_format::{Evidence, Field, FileWriter, FormId, Join, OwnedCell, RecordingFile, RunId, RunStart, StartReason};

fn tables<'w>(writer: &'w mut FileWriter<Vec<u8>>, run: RunId) -> FormTables<'w> {
    let (registry, run) = writer.run_with_forms(run).expect("the run is open");
    FormTables::new(registry, run)
}

fn start(steps: &[Step], run: &[usize], at: usize) -> RunStart {
    let first = steps[run[0]].hour;
    let join = (at > 0).then(|| Join { parent: RunId(at as u32 - 1), hour: first, evidence: Evidence::Only, carried: false });
    RunStart { first, reason: StartReason::Start, join, candidates: Vec::new(), branch: Some(1), loaded: steps[run[0]].load.then_some(first) }
}

fn write(steps: &[Step], stop: Option<usize>) -> Vec<u8> {
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording");
    let mut form = EngagedForm::default();
    let mut written = 0;
    for (at, run) in testing::runs(steps).iter().enumerate() {
        let id = RunId(at as u32);
        let start = start(steps, run, at);
        writer.begin_run(id, start.clone()).expect("the run begins");
        form.begin_run(&RunBegin { run: id, branch: 1, start: &start, committed: None }, &mut tables(&mut writer, id));
        for (n, &step) in run.iter().enumerate() {
            let step = &steps[step];
            form.hour_frame(step.hour, n == 0, step.frame.as_ref(), &mut tables(&mut writer, id));
            writer.end_hour(id, step.hour).expect("the hour ends");
            written += 1;
            if stop == Some(written) {
                let mut saved = Writer::default();
                form.save(&mut saved);
                writer.commit().expect("the recording commits");
                let mut resumed = EngagedForm::default();
                resumed.load(&mut Reader::new(&saved.bytes)).expect("the saved form loads");
                form = resumed;
            }
        }
        writer.finish_run(id).expect("the run finishes");
    }
    writer.into_sink()
}

fn read_back(bytes: Vec<u8>, steps: &[Step]) -> Vec<AtHour> {
    let file = RecordingFile::open(Arc::new(bytes)).expect("the recording opens");
    let form = file.root().forms.iter().position(|decl| decl.name == form::NAME).expect("the form is declared");
    let mut out = Vec::new();
    for (at, run) in testing::runs(steps).iter().enumerate() {
        let dir = file.run_dir(RunId(at as u32)).expect("the run directory reads");
        let table = dir.tables.iter().position(|held| held.spec.table == TableId::Form(FormId(form as u16))).expect("the run declares the form");
        let value = dir.tables[table].spec.column(Field::Value(form::VALUE)).expect("the value field");
        let keys = file.keys(&dir.tables[table]).expect("keys read");
        for &step in run {
            let hour = steps[step].hour;
            let alive = column_at(&file, &dir, table, 0, hour).expect("the alive column reads").unwrap_or_default();
            let values = column_at(&file, &dir, table, value, hour).expect("the value column reads").unwrap_or_default();
            let rows = alive.iter().enumerate().filter(|(_, living)| matches!(living, OwnedCell::Number(_))).map(|(ordinal, _)| {
                let key = keys.key(ordinal as u32).expect("an assigned ordinal");
                match &values[ordinal] {
                    OwnedCell::Number(number) => (key, *number),
                    other => panic!("hour {hour}: a live row holds {other:?}, not a number"),
                }
            });
            out.push(AtHour::read(rows).expect("the hour's rows read"));
        }
    }
    out
}

fn expected(steps: &[Step]) -> Vec<AtHour> {
    let mut out = Vec::new();
    for (at, run) in testing::runs(steps).iter().enumerate() {
        let mut fold = Recording::new(at > 0);
        for &step in run {
            let step = &steps[step];
            fold.hour(step.hour, step.frame.as_ref(), step.load, false);
            out.push(AtHour::of(&fold));
        }
    }
    out
}

#[test]
fn the_engagement_form_read_back_at_every_hour_equals_its_run_s_fold() {
    let steps = testing::campaign();
    let truth = expected(&steps);
    assert_eq!(read_back(write(&steps, None), &steps), truth);
    assert!(truth.iter().any(|at| !at.sides[fold::LAND].is_empty()) && truth.iter().any(|at| !at.icons[fold::NAVAL_ICON].is_empty()));
}

#[test]
fn an_engagement_form_stopped_and_taken_up_after_any_hour_reads_back_as_if_unbroken() {
    let steps = testing::campaign();
    let truth = expected(&steps);
    for stop in 1..=steps.len() {
        assert_eq!(read_back(write(&steps, Some(stop)), &steps), truth, "stopped after {stop} written hours");
    }
}
