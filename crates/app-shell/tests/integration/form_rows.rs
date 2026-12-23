use crate::common;

use std::path::{Path, PathBuf};

use dashboard_base::test_fixtures::{LEADERS_LOADED, fixture_leaders_recording};
use recorder_forms::recorded::OpenControl;
use recorder_forms::rows::{FormRow, FormRows, UNBUILT, agrees, build, layout};
use recording::{Choices, Hour, Refusal};
use recording_format::{Carry, FormKind};
use replay::campaign::recorded::Threads;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[derive(Default)]
struct Met {
    built: usize,
    joined: usize,
    births: usize,
    deaths: usize,
    cells: usize,
    refused_unions: usize,
}

fn kept_by_row(folder: &Path, path: &Path, met: &mut Met) {
    let control = OpenControl { cache_root: Some(folder.join("cache")), ..OpenControl::default() };
    let recorded = recorder_forms::recorded::open(path, Threads::Global, &control).unwrap().recorded;
    let reader = recorded.reader();
    let choices = Choices::default();
    let going = recording::Generation::new(0);
    let seen = |rows: Vec<FormRow>| {
        let mut rows: Vec<_> = rows.into_iter().map(|(key, rank, row, cells, name)| (key, rank, row, cells, name.map(|name| name.to_vec()))).collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
    };
    for tip in reader.branches().tips(&choices) {
        let line = reader.line(tip.id, &choices).unwrap();
        let hours: Vec<Hour> = line.stretches.iter().flat_map(|stretch| stretch.first..=stretch.last).collect();
        let (first, last) = (hours[0], hours[hours.len() - 1]);
        let middle = hours[hours.len() / 2];
        let asked = [last, first, middle, first + 1, last - 1, middle - 1, first];
        let joined = line.stretches.len() > 1;
        for (decl, registration) in recorder_forms::decl::written() {
            if !registration.chain() || decl.not_live.is_some() || recorder_forms::kind_of(decl, registration) != FormKind::Points {
                continue;
            }
            for instance in recorder_forms::instances(registration.descriptor()) {
                let name = recorder_forms::form_name(&instance);
                let (Ok(form), Ok(attrs)) = (recorder_forms::back::form_of(reader, registration, &name), recorder_forms::back::form_of(reader, registration, &format!("{name}{}", recorder_forms::TABLE))) else { continue };
                let (kept, width) = layout(reader, &going, &line, attrs, decl, registration).unwrap_or_else(|why| panic!("{name} on branch {}: its columns do not read: {why:?}", tip.id));
                let bytes = match build(reader, &going, &line, form, &name, &kept, width) {
                    Ok(bytes) => bytes,
                    Err(Refusal::Refused { name: UNBUILT, detail }) if joined && decl.carry == Carry::Union => {
                        assert!(detail.contains("Union across a join"), "{name} on branch {} is refused for the wrong reason: {detail}", tip.id);
                        met.refused_unions += 1;
                        continue;
                    }
                    Err(why) => panic!("{name} on branch {}: its rows are not kept by row: {why:?}", tip.id),
                };
                let file = folder.join(format!("{}-{}.rows", tip.id, name.replace(|c: char| !c.is_ascii_alphanumeric(), "_")));
                std::fs::write(&file, &bytes).unwrap();
                let rows = FormRows::open(std::fs::File::open(&file).unwrap()).unwrap();
                agrees(reader, &going, &line, form, &rows, &kept, width, &hours).unwrap_or_else(|why| panic!("{name} on branch {}: {why}", tip.id));
                let shown: Vec<_> = hours.iter().map(|&hour| seen(rows.at(hour, "", &kept, width).unwrap())).collect();
                for (at, pair) in shown.windows(2).enumerate() {
                    let (before, now) = (&pair[0], &pair[1]);
                    met.births += now.iter().filter(|row| !before.iter().any(|held| held.0 == row.0)).count();
                    met.deaths += before.iter().filter(|held| !now.iter().any(|row| row.0 == held.0)).count();
                    met.cells += now.iter().filter(|row| before.iter().any(|held| held.0 == row.0 && held.3 != row.3)).count();
                    let (a, b) = (hours[at], hours[at + 1]);
                    let unchanged = rows.unchanged(a, b, "").unwrap();
                    assert_eq!(unchanged, rows.unchanged(b, a, "").unwrap(), "{name} on branch {}: unchanged reads the same either way between hours {a} and {b}", tip.id);
                    assert!(!unchanged || before == now, "{name} on branch {}: the rows file says nothing changed between hours {a} and {b}, but its rows differ", tip.id);
                }
                for &hour in &asked {
                    let every = seen(rows.at(hour, "", &kept, width).unwrap());
                    let mut prefixes: Vec<String> = vec![String::new(), "\u{7f}".to_owned()];
                    for (_, _, key, ..) in &every {
                        let key = key.as_ref().unwrap().as_str();
                        prefixes.extend([key.to_owned(), key.chars().take(key.chars().count() / 2).collect(), key.chars().take(1).collect()]);
                    }
                    for prefix in &prefixes {
                        let expected: Vec<_> = every.iter().filter(|row| row.2.as_ref().unwrap().as_str().starts_with(prefix.as_str())).cloned().collect();
                        assert_eq!(seen(rows.at(hour, prefix, &kept, width).unwrap()), expected, "{name} on branch {} at hour {hour}: the rows under {prefix:?} are those of the whole answer whose keys begin with it", tip.id);
                    }
                }
                met.built += 1;
                met.joined += usize::from(joined && shown.iter().any(|rows| !rows.is_empty()));
            }
        }
    }
}

#[test]
fn a_points_form_kept_by_row_shows_at_every_hour_exactly_the_rows_its_stored_form_shows_and_a_key_prefix_finds_exactly_its_rows() {
    let _readers = common::recording_readers();
    let folder = Folder(std::env::temp_dir().join(format!("bp-form-rows-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let mut met = Met::default();
    let rich = folder.0.join("rich.battleplan");
    common::rich::recording(&rich, b"form-rows-rich");
    kept_by_row(&folder.0, &rich, &mut met);
    let loaded = folder.0.join("loaded.battleplan");
    fixture_leaders_recording(&loaded, b"form-rows-loaded", &LEADERS_LOADED);
    kept_by_row(&folder.0, &loaded, &mut met);
    assert!(met.built >= 20 && met.joined >= 1, "forms kept by row: {} in all, {} with rows across a join", met.built, met.joined);
    assert!(met.births > 0 && met.deaths > 0 && met.cells > 0, "the forms' rows are born {} times, die {} times and change a cell {} times", met.births, met.deaths, met.cells);
    assert!(met.refused_unions > 0, "a form that unites its rows across a join is refused, not kept by row");
}

#[test]
fn a_dashboard_answer_asked_for_the_rows_under_a_key_prefix_is_made_from_the_rows_file_and_shows_exactly_those_rows_of_the_whole_answer() {
    use dashboard_engine::live::{Ask, Generation};

    let _readers = common::recording_readers();
    let folder = Folder(std::env::temp_dir().join(format!("bp-form-rows-asked-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("rich.battleplan");
    common::rich::recording(&path, b"form-rows-asked");
    let control = OpenControl { cache_root: Some(folder.0.join("cache")), ..OpenControl::default() };
    let (opened, _) = app_shell::native::Native::open_with(&path, app_shell::native::campaign(&path).unwrap(), &app_state::session::Joins::new(), &control).unwrap();
    let generation = Generation::new(0);
    let points = || recorder_forms::decl::written().filter(|(decl, registration)| registration.chain() && decl.not_live.is_none() && recorder_forms::kind_of(decl, *registration) == FormKind::Points);
    let names: Vec<String> = points().flat_map(|(_, registration)| recorder_forms::instances(registration.descriptor())).map(|instance| recorder_forms::form_name(&instance)).collect();
    let rows_in = recorder_forms::local_cache::recording_dir_in(&folder.0.join("cache"), opened.native.reader().file().unwrap(), None);
    opened.native.keep_rows(&rows_in, &names, &generation);
    let live = opened.native.live(opened.recording.branches[0].id).unwrap();
    let stretches = live.reader().stretches();
    let (first, last) = (stretches[0].1, stretches[stretches.len() - 1].2);
    let asked = |instance: &dataset::Instance, hour: Hour| live.answer(&[Ask { instance: instance.clone(), at: live.at(hour) }], &generation).remove(0);
    let middle = first + (last - first) / 2;
    let (mut by_rows, mut refused) = (0usize, 0usize);
    for (_, registration) in points() {
        for whole in recorder_forms::instances(registration.descriptor()) {
            let Ok(shown) = asked(&whole, last) else { continue };
            let Some(prefix) = shown.state.table.rows().iter().find_map(|row| row.key.as_str().split_once('#').map(|(tag, _)| format!("{tag}#"))) else { continue };
            let only = whole.clone().only(&prefix);
            let before = live.reader().counts().forms_by_rows;
            let _ = asked(&only, last);
            let Some(kept) = live.reader().rows_kept(&only) else { continue };
            assert_eq!(live.reader().counts().forms_by_rows > before, kept, "{only}: an answer is made from its rows file exactly when the file is kept");
            if !kept {
                refused += 1;
                continue;
            }
            by_rows += 1;
            for hour in [last, first, middle, last - 1, first + 1, middle, last] {
                let (whole, picked) = (asked(&whole, hour), asked(&only, hour));
                match (whole, picked) {
                    (Ok(whole), Ok(picked)) => {
                        let rows = |state: &dataset::State, under: &str| state.table.rows().iter().filter(|row| row.key.as_str().starts_with(under)).map(|row| (row.key.as_str().to_owned(), format!("{:?}", row.cells))).collect::<Vec<_>>();
                        assert_eq!(rows(&picked.state, ""), rows(&whole.state, &prefix), "{only} under {prefix:?} at hour {hour}: the rows asked for are those of the whole answer, in its order");
                        assert_eq!(format!("{:?}", picked.state.table.columns()), format!("{:?}", whole.state.table.columns()), "{only} at hour {hour}: the same columns");
                        assert_eq!((format!("{:?}", picked.state.missing), format!("{:?}", picked.standing)), (format!("{:?}", whole.state.missing), format!("{:?}", whole.standing)), "{only} at hour {hour}: missing and standing read as the whole answer's");
                    }
                    (whole, picked) => assert_eq!(format!("{:?}", picked.err()), format!("{:?}", whole.err()), "{only} at hour {hour}: refused as the whole answer is"),
                }
            }
        }
    }
    assert!(by_rows >= 3, "datasets answered from their rows files: {by_rows}, refused {refused}");
    let kept: Vec<_> = walkdir(&folder.0.join("cache")).into_iter().filter(|path| path.extension().is_some_and(|ext| ext == "rows")).collect();
    assert!(kept.len() >= by_rows, "each rows file is kept beside its forms: {kept:?}");
}

fn walkdir(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out
}

#[test]
fn a_dashboard_answer_stepped_from_another_hour_of_a_finished_recording_is_the_answer_read_afresh_and_no_fold_starts_over_to_make_it() {
    use dashboard_engine::live::{Ask, Generation};
    use dataset::Registration;

    let _readers = common::recording_readers();
    let folder = Folder(std::env::temp_dir().join(format!("bp-stepped-answers-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("rich.battleplan");
    common::rich::recording(&path, b"stepped-answers");
    let control = OpenControl { cache_root: Some(folder.0.join("cache")), ..OpenControl::default() };
    let (opened, _) = app_shell::native::Native::open_with(&path, app_shell::native::campaign(&path).unwrap(), &app_state::session::Joins::new(), &control).unwrap();
    let live = opened.native.live(opened.recording.branches[0].id).unwrap();
    let (_, first, last) = live.reader().stretches()[0];
    assert!(last - first >= 8, "the recording's first stretch holds hours {first} to {last}");
    let ahead = [first + 2, first + 3, first + 4, first + 7, last];
    let hours: Vec<Hour> = ahead.into_iter().chain([last - 1, first + 3, first + 4, first + 2, last]).collect();
    let generation = Generation::new(0);
    let logged = |registration: Registration| registration.inputs().iter().any(|input| replay_data::rows::LOGS.contains(&input.table));
    let (mut answers, mut started_over) = (0usize, Vec::new());
    for registration in catalogue::datasets().filter(|registration| !logged(*registration)) {
        let instance = registration.descriptor().instance(registration.descriptor().defaults());
        let read = |live: &dashboard_engine::Live, hour: Hour| {
            live.answer(&[Ask { instance: instance.clone(), at: live.at(hour) }], &generation).remove(0).map(|answer| (answer.state, answer.standing)).map_err(|why| format!("{why:?}"))
        };
        for (at, &hour) in hours.iter().enumerate() {
            let before = live.reader().counts().work.rebuilt;
            let stepped = read(&live, hour);
            assert_eq!(stepped, read(&live.apart(), hour), "{instance} at hour {hour}, reached from {:?}: the answer read afresh", at.checked_sub(1).map(|at| hours[at]));
            answers += usize::from(stepped.is_ok());
            if at < ahead.len() && live.reader().counts().work.rebuilt > before {
                started_over.push(format!("{instance} at hour {hour}"));
            }
        }
    }
    let work = live.reader().counts().work;
    assert!(answers >= 200 && work.stepped >= 100, "{answers} answers, {} of their folds stepped", work.stepped);
    assert!(started_over.is_empty(), "a fold already held at an earlier hour started over: {started_over:?}");
}

fn losses_of_two_countries(path: &Path) -> Vec<Hour> {
    use replay_data::rows::{CombatLogEquipmentRow, CombatLogStateRow, EquipmentDestructionCause, EquipmentDestructionCoverage, EquipmentDestructionRow, SunkShipsRow, TableId, TableRows, VariantDefinitionRow};
    use replay_frame::frame::TableView;

    const HOURS: Hour = 30;
    const COUNTRIES: [u32; 2] = [701, 801];
    const DESIGN: u64 = (4 << 32) | 0x46;
    dashboard_base::test_fixtures::fixture_loads_with(path, b"losses-of-two", &[(0..HOURS, 0)], &|hour, frame| {
        let logged = COUNTRIES.map(|country| CombatLogEquipmentRow { country, group: 1, variant: 4, amount_raw: 100_000 * i64::from(hour + 1), ..Default::default() });
        let destroyed = COUNTRIES.map(|country| EquipmentDestructionRow { country, cause: EquipmentDestructionCause::Attrition, variant: DESIGN, amount_raw: 100_000, coverage: EquipmentDestructionCoverage::Complete.into(), unavailable_reason: String::new().into() });
        for (table, rows) in [
            (TableId::VariantDefinitions, TableRows::VariantDefinitions(vec![VariantDefinitionRow { id: DESIGN, creator_link: COUNTRIES[0], origin_link: COUNTRIES[0], ..Default::default() }])),
            (TableId::CombatLogEquipment, TableRows::CombatLogEquipment(logged.to_vec())),
            (TableId::CombatLogState, TableRows::CombatLogState(vec![CombatLogStateRow { viewing_country_raw: 0, prune_observed: 1 }])),
            (TableId::EquipmentDestruction, TableRows::EquipmentDestruction(destroyed.to_vec())),
            (TableId::SunkShips, TableRows::SunkShips(vec![SunkShipsRow::default()])),
            (TableId::SunkConvoys, TableRows::SunkConvoys(Vec::new())),
            (TableId::LendLeaseEquipment, TableRows::LendLeaseEquipment(Vec::new())),
        ] {
            frame.tables[table.index()] = TableView::Complete(rows).into();
            frame.metrics.table_ns[table.index()] = 1;
        }
    });
    (1..HOURS - 1).collect()
}

#[test]
fn one_country_of_a_table_is_answered_from_the_whole_table_when_that_is_asked_beside_it_being_made_or_already_held() {
    use dashboard_engine::live::{Ask, Generation, Live};
    use dataset::{Instance, Registration, Shape, Unplaced};

    let _readers = common::recording_readers();
    let folder = Folder(std::env::temp_dir().join(format!("bp-rows-beside-whole-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let formed = |name: &str| recorder_forms::decl::written().any(|(decl, _)| decl.name == name && decl.not_live.is_none());
    let mut by_country: Vec<(Registration, Unplaced)> = Vec::new();
    for registration in catalogue::datasets().filter(|registration| registration.chain() && !formed(registration.name())) {
        match registration.descriptor().shape {
            Shape::Countries(unplaced) => by_country.push((registration, unplaced)),
            _ => assert!(!catalogue::read_by_rows(registration.name()), "a view asks {} for one country, so it declares whose the rows are that it cannot place", registration.name()),
        }
    }
    let (linked, losses) = (folder.0.join("linked.battleplan"), folder.0.join("losses.battleplan"));
    let steps = common::columns::recording(&linked, &by_country.iter().map(|&(registration, _)| registration).collect::<Vec<_>>());
    let recordings = [(&linked, steps.iter().flat_map(|step| [step.before, step.after]).collect()), (&losses, losses_of_two_countries(&losses))];
    let mut unchecked: std::collections::BTreeMap<String, Vec<String>> = by_country.iter().flat_map(|(registration, _)| recorder_forms::instances(registration.descriptor())).map(|whole| (whole.to_string(), Vec::new())).collect();
    let mut checked = std::collections::BTreeSet::new();
    for (path, hours) in &recordings {
        let hours: &Vec<Hour> = hours;
        let (early, late) = (hours[1], hours[hours.len() - 2]);
        let control = OpenControl { cache_root: Some(folder.0.join("cache")), ..OpenControl::default() };
        let (opened, _) = app_shell::native::Native::open_with(path, app_shell::native::campaign(path).unwrap(), &app_state::session::Joins::new(), &control).unwrap();
        let live = opened.native.live(opened.recording.branches[0].id).unwrap();
        let generation = Generation::new(0);
        let read = |live: &Live, instance: &Instance, hour: i32, generation: &Generation| {
            live.answer(&[Ask { instance: instance.clone(), at: live.at(hour) }], generation).remove(0).map(|answer| (answer.state, answer.standing)).map_err(|why| format!("{why:?}"))
        };
        let built = |live: &Live| live.reader().counts().work.built;
        let read_new = |instance: &Instance, hour: i32| {
            let new = live.apart();
            let answer = read(&new, instance, hour, &generation);
            assert!(built(&new) >= 1, "{instance}: the answer compared with is made by a fold begun for it");
            answer
        };
        let mut nothing = |whole: &Instance, why: String| {
            if let Some(said) = unchecked.get_mut(&whole.to_string()) {
                said.push(why);
            }
        };
        for &(registration, unplaced) in &by_country {
            for whole in recorder_forms::instances(registration.descriptor()) {
                let shown = match read_new(&whole, late) {
                    Ok(shown) => shown,
                    Err(why) => {
                        nothing(&whole, format!("refused: {why}"));
                        continue;
                    }
                };
                let countries: std::collections::BTreeSet<&str> = shown.0.table.rows().iter().filter_map(|row| row.key.as_str().split('/').find(|part| part.contains('#'))).filter(|country| !country.starts_with('#')).collect();
                let Some(&first) = countries.first() else {
                    nothing(&whole, format!("no row of any country: {:?}", shown.0.missing));
                    continue;
                };
                let population = &shown.0.population;
                let shareable = population.breakdown.is_none() && (unplaced == Unplaced::OfNoCountry || (population.unplaced == 0 && population.refused.is_none()));
                let holding = live.apart();
                for &hour in hours.iter().filter(|&&hour| hour < late) {
                    let _ = read(&holding, &whole, hour, &generation);
                }
                assert_eq!(read(&holding, &whole, late, &generation), Ok(shown.clone()), "{whole} at hour {late}, reached step by step: the answer of a fold begun for it");
                let tag = |country: &str| country.split_once('#').unwrap().0.to_owned();
                let asked = countries.iter().flat_map(|country| [(format!("{}#", tag(country)), true), (format!("{country}#"), false)]).chain([("QQQ#".to_owned(), false)]);
                for (rows, by_tag) in asked {
                    let (only, held) = (whole.clone().only(&rows), built(&holding));
                    let alone = read_new(&only, late);
                    assert!(rows == "QQQ#" || alone.as_ref().is_ok_and(|(state, _)| !state.table.rows().is_empty()), "{only} at hour {late}: a country with rows in the whole table has them when it is asked for alone");
                    assert_eq!(read(&holding, &only, late, &generation), alone, "{only} at hour {late}: asked while the whole table is held, it is the answer read by itself");
                    assert_eq!(built(&holding) == held, by_tag && shareable, "{only}: the whole table held answers a country asked for by its tag, and nothing else");
                    assert_eq!(read(&holding, &only, early, &generation), read_new(&only, early), "{only} at hour {early}, the other end of a range, where the whole table is not held");
                }
                let only = whole.clone().only(&format!("{}#", tag(first)));
                let (alone, begun) = (read_new(&only, late), {
                    let new = live.apart();
                    let _ = read(&new, &whole, late, &generation);
                    built(&new)
                });
                let ask = |instance: &Instance| Ask { instance: instance.clone(), at: live.at(late) };
                for asks in [[ask(&only), ask(&whole)], [ask(&whole), ask(&only)]] {
                    let beside = live.apart();
                    let at = asks.iter().position(|ask| ask.instance == only).unwrap();
                    let mut answers: Vec<_> = beside.answer(&asks, &generation).into_iter().map(|answer| answer.map(|answer| (answer.state, answer.standing)).map_err(|why| format!("{why:?}"))).collect();
                    assert_eq!(answers.remove(at), alone, "{only} asked beside the whole table is the answer read by itself");
                    assert_eq!(answers.remove(0), Ok(shown.clone()), "{whole} reads the same with {only} beside it");
                    assert_eq!(built(&beside) == begun, shareable, "{whole} asked with {only} beside it");
                }
                let (meanwhile, left) = (live.apart(), Generation::new(0));
                std::thread::scope(|scope| {
                    let making = scope.spawn(|| read(&meanwhile, &whole, late, &generation));
                    while meanwhile.reader().making() == 0 && !making.is_finished() {
                        std::hint::spin_loop();
                    }
                    let leaving = scope.spawn(|| read(&meanwhile, &only, late, &left));
                    left.move_to(1);
                    assert_eq!(read(&meanwhile, &only, late, &generation), alone, "{only} asked while the whole table is being made is the answer read by itself");
                    let left = leaving.join().unwrap();
                    assert!(left == alone || left.as_ref().is_err_and(|why| why == "Cancelled"), "{only}: a question nobody waits for any more ends there: {left:?}");
                    assert_eq!(making.join().unwrap(), Ok(shown.clone()));
                });
                assert_eq!(built(&meanwhile) == begun, shareable, "{only}: asked while the whole table is being made");
                checked.insert(whole.to_string());
            }
        }
    }
    unchecked.retain(|whole, _| !checked.contains(whole));
    assert!(unchecked.is_empty(), "these tables can be asked for one country, but no recording gives them anything to share, so nothing was checked:\n{unchecked:#?}");
}
