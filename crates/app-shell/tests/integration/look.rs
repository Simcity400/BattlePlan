use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;

use app_state::document::Stored;
use app_state::layout::{Catalogue, Cell, Share, PageId, PagesDocument, Placement, PlacementId, ViewRef};
use app_state::settings::{Motion, Scheme, Settings};
use serde_json::{Value, json};

const NARROW: [u32; 2] = [800, 600];
const WIDE: [u32; 2] = [1280, 800];

const VIEWS: [(&str, &str); 8] = [
    ("army-size", "lines"),
    ("army-size", "mix"),
    ("army-size", "race"),
    ("army-size", "table"),
    ("factories", "country"),
    ("factories", "lines"),
    ("factories", "mix"),
    ("factories", "race"),
];

struct Run {
    dir: PathBuf,
}

impl Run {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("battleplan-look-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
        Self { dir }
    }

    fn data(&self, sub: &str) -> PathBuf {
        let path = self.dir.join(sub);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn config(&self, sub: &str) -> PathBuf {
        let path = self.data(sub).join(platform::Layout::CURRENT.app_folder());
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn recording(&self, name: &str) -> String {
        let path = self.data("Recordings").join(format!("{name}.battleplan"));
        common::cached_fixture_recording(&path, dashboard_core::test_fixtures::CAMPAIGN, 48);
        path.to_string_lossy().into_owned()
    }

    fn play(&self, data_sub: &str, size: [u32; 2], steps: Vec<Value>) {
        let read = |step: &Value| step["shot"].as_str().map(|shot| json!({ "snapshot": read_beside(Path::new(shot)) }));
        let steps: Vec<Value> = std::iter::once(json!({ "scratch": self.dir.to_string_lossy() })).chain(steps.into_iter().flat_map(|step| std::iter::once(step.clone()).chain(read(&step)))).collect();
        let script = self.dir.join(format!("script-{data_sub}.json"));
        let end = self.dir.join(format!("end-{data_sub}.json"));
        std::fs::write(&script, serde_json::to_vec(&Value::Array(steps)).unwrap()).unwrap();
        let elsewhere = self.dir.join("elsewhere");
        let mut command = Command::new(common::battleplan());
        command
            .arg("--headless")
            .arg("--data")
            .arg(self.data(data_sub))
            .arg("--script")
            .arg(&script)
            .arg("--snapshot")
            .arg(&end)
            .arg("--size")
            .arg(format!("{}x{}", size[0], size[1]));
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
        command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
        command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
        command.env("BATTLEPLAN_HEADLESS_NO_DRAW", "1");
        let out = command.output().unwrap();
        assert!(out.status.success(), "the headless run failed: {}", String::from_utf8_lossy(&out.stderr));
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fixture_pages() -> PagesDocument {
    let catalogue = app_shell::catalogue::build();
    let placements: Vec<Placement> = VIEWS
        .iter()
        .enumerate()
        .map(|(at, &(kind, view))| {
            let entry = catalogue.view(&ViewRef { kind: kind.to_owned(), view: view.to_owned() }).unwrap_or_else(|| panic!("{kind}/{view} is in the catalogue"));
            let at = u16::try_from(at).unwrap();
            let cell = Cell { x: Share::new(u32::from(at % 3), 3), y: at / 3 * 10, w: Share::new(1, 3), h: 10 };
            catalogue.placement(&entry.view, PlacementId(u32::from(at) + 1), Some(cell)).unwrap()
        })
        .collect();
    let mut document = Catalogue::default().document();
    let page = &mut document.pages[0];
    page.id = PageId("fixture".to_owned());
    page.label = Some("Fixture".to_owned());
    page.layouts[0].placements = placements;
    document.shown = page.id.clone();
    document
}

fn write_settings(config: &Path, scheme: Scheme) {
    let mut settings = Settings::default();
    settings.appearance.scheme = scheme;
    settings.appearance.motion = Motion::Reduced;
    std::fs::write(config.join("settings.json"), serde_json::to_vec(&Stored(settings)).unwrap()).unwrap();
}

fn write_pages(config: &Path) {
    std::fs::write(config.join("pages.json"), serde_json::to_vec(&Stored(fixture_pages())).unwrap()).unwrap();
}

fn frames(count: u32) -> Value {
    json!({ "frames": { "count": count, "dt": 1.0 / 60.0 } })
}

fn app(event: Value) -> Value {
    json!({ "app": event })
}

fn shot_step(path: &Path) -> Value {
    json!({ "shot": path.to_string_lossy() })
}

fn read_beside(shot: &Path) -> PathBuf {
    shot.with_extension("json")
}

fn showing(shot: &Path, shows: impl Fn(&str) -> bool) -> Vec<[f32; 4]> {
    let read: Value = serde_json::from_slice(&std::fs::read(read_beside(shot)).unwrap()).unwrap();
    let matching_control = |node: &Value| node["role"] != "TextRun" && ["label", "value"].iter().any(|key| node[key].as_str().is_some_and(&shows));
    read["accessibility"].as_array().unwrap().iter().filter(|node| matching_control(node)).filter_map(|node| serde_json::from_value(node["bounds"].clone()).ok()).collect()
}

fn naming(run: &Run, shot: &Path) -> Vec<[f32; 4]> {
    let scratch = run.dir.to_string_lossy();
    showing(shot, |text| text.contains(&*scratch))
}

fn varying(run: &Run, shot: &Path) -> Vec<[f32; 4]> {
    let scratch = run.dir.to_string_lossy();
    showing(shot, |text| text.contains(&*scratch) || text.contains(dashboard_core::config::MISSING_GAME))
}

fn blanked(shot: &app_harness::Shot, rects: &[[f32; 4]]) -> app_harness::Shot {
    let mut out = shot.clone();
    let (w, h) = (out.width as usize, out.height as usize);
    let span = |a: f32, b: f32, end: usize| (a.floor().max(0.0) as usize).min(end)..(b.ceil().max(0.0) as usize).min(end);
    for &[x0, y0, x1, y1] in rects {
        let xs = span(x0, x1, w);
        for y in span(y0, y1, h) {
            out.rgba[(y * w + xs.start) * 4..(y * w + xs.end) * 4].fill(0);
        }
    }
    out
}

fn golden(name: &str, path: &Path, run: &Run, failures: &mut Vec<String>) {
    let shot = app_harness::Shot::read_png(path).unwrap_or_else(|e| panic!("read capture {}: {e}", path.display()));
    let shot = blanked(&shot, &naming(run, path));
    if let Some(dir) = std::env::var_os("BATTLEPLAN_CAPTURES").map(PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        shot.write_png(&dir.join(format!("{name}.png"))).expect("write capture");
    }
    let dir = manifest_dir().join("goldens");
    let target = dir.join(format!("{name}.png"));
    if std::env::var_os("BATTLEPLAN_BLESS").is_some() {
        std::fs::create_dir_all(&dir).unwrap();
        shot.write_png(&target).expect("write golden");
        return;
    }
    let want = app_harness::Shot::read_png(&target).unwrap_or_else(|e| panic!("{}: {e}; run with BATTLEPLAN_BLESS=1 to create it", target.display()));
    let mut varies = varying(run, path);
    if cfg!(not(windows)) && [shot.width, shot.height] == WIDE {
        varies.push(windows_recorder_glyph());
    }
    let d = blanked(&shot, &varies).compare_to_golden(&blanked(&want, &varies)).expect("golden has the same size");
    if !d.is_raster_noise() {
        let failed = std::env::temp_dir().join(format!("{name}.actual.png"));
        shot.write_png(&failed).expect("write actual");
        failures.push(format!("{name} differs from its golden: {d:?}; actual written to {}", failed.display()));
    }
}

fn windows_recorder_glyph() -> [f32; 4] {
    let c = scene_style::FamilyStyles::at(scene_style::Scale::ONE).chrome;
    let inset = (c.gear_size - c.gear_glyph_size) / 2.0;
    let x = c.side_pad_left + c.gear_size + c.side_nav_gap + inset;
    let y = WIDE[1] as f32 - c.side_pad_bottom - c.gear_size + inset;
    [x, y, x + c.gear_glyph_size, y + c.gear_glyph_size]
}

fn first_card() -> String {
    use app_shell::add_widgets::{Filter, cards, listing};
    let catalogue = app_shell::catalogue::build();
    let all = cards(&catalogue);
    let first = listing(&all, "", &Filter::All, &[])[0].1[0];
    assert!(VIEWS.iter().all(|(kind, _)| *kind != first.kind), "the first card names no widget the page already shows, so its press reaches the card");
    first.title.to_owned()
}

#[test]
fn first_run_dashboard_settings_and_the_widget_picker_match_their_goldens_in_both_themes_and_widths() {
    let run = Run::new("whole");
    let recording = run.recording("campaign");
    let card = first_card();
    let mut failures = Vec::new();

    for (scheme, mode) in [(Scheme::Dark, "dark"), (Scheme::Light, "light")] {
        let first_sub = format!("first-{mode}");
        write_settings(&run.config(&first_sub), scheme);
        let first_narrow = run.path(&format!("first_run_narrow_{mode}.png"));
        let first_wide = run.path(&format!("first_run_wide_{mode}.png"));
        run.play(
            &first_sub,
            NARROW,
            vec![
                frames(1),
                json!("settle"),
                frames(1),
                shot_step(&first_narrow),
                json!({ "resize": WIDE }),
                frames(1),
                json!("settle"),
                frames(1),
                shot_step(&first_wide),
            ],
        );
        for shot in [&first_narrow, &first_wide] {
            assert!(!naming(&run, shot).is_empty(), "the first run shows its default recordings folder, under this run's own folder");
        }
        golden(&format!("first_run_narrow_{mode}"), &first_narrow, &run, &mut failures);
        golden(&format!("first_run_wide_{mode}"), &first_wide, &run, &mut failures);

        let open_sub = format!("open-{mode}");
        let open_config = run.config(&open_sub);
        write_settings(&open_config, scheme);
        write_pages(&open_config);
        let dash_wide = run.path(&format!("dashboard_wide_{mode}.png"));
        let dash_narrow = run.path(&format!("dashboard_narrow_{mode}.png"));
        let settings_narrow = run.path(&format!("settings_narrow_{mode}.png"));
        let settings_wide = run.path(&format!("settings_wide_{mode}.png"));
        let picker_wide = run.path(&format!("picker_wide_{mode}.png"));
        let picker_narrow = run.path(&format!("picker_narrow_{mode}.png"));
        let picker_details = run.path(&format!("picker_narrow_details_{mode}.png"));
        run.play(
            &open_sub,
            WIDE,
            vec![
                app(json!({ "Load": &recording })),
                json!("settle"),
                frames(1),
                app(json!({ "Go": "Analytics" })),
                frames(1),
                json!("settle"),
                frames(1),
                json!("settle"),
                frames(1),
                shot_step(&dash_wide),
                json!({ "resize": NARROW }),
                frames(1),
                json!("settle"),
                frames(1),
                shot_step(&dash_narrow),
                app(json!({ "Go": { "Settings": "Appearance" } })),
                frames(1),
                json!("settle"),
                frames(1),
                shot_step(&settings_narrow),
                json!({ "resize": WIDE }),
                frames(1),
                json!("settle"),
                frames(1),
                shot_step(&settings_wide),
                app(json!({ "Go": "Analytics" })),
                frames(1),
                app(json!({ "Pages": "Picker" })),
                frames(1),
                json!("settle"),
                frames(1),
                shot_step(&picker_wide),
                json!({ "resize": NARROW }),
                frames(1),
                json!("settle"),
                frames(1),
                shot_step(&picker_narrow),
                json!({ "press": card }),
                frames(1),
                json!("settle"),
                frames(1),
                shot_step(&picker_details),
            ],
        );
        golden(&format!("dashboard_wide_{mode}"), &dash_wide, &run, &mut failures);
        golden(&format!("dashboard_narrow_{mode}"), &dash_narrow, &run, &mut failures);
        golden(&format!("settings_narrow_{mode}"), &settings_narrow, &run, &mut failures);
        golden(&format!("settings_wide_{mode}"), &settings_wide, &run, &mut failures);
        golden(&format!("picker_wide_{mode}"), &picker_wide, &run, &mut failures);
        golden(&format!("picker_narrow_{mode}"), &picker_narrow, &run, &mut failures);
        golden(&format!("picker_narrow_details_{mode}"), &picker_details, &run, &mut failures);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR when it runs a test"))
}
