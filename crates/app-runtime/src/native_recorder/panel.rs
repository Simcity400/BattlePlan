use super::{Options, active, failed, status, stop, summary};
use crate::{agent, brand, recorder_launch::RECORDER, style};
use app_agent::Failure;
use recorder_replay::{native, replay_io};
use serde_json::Value;
use std::{
    path::PathBuf,
    process::{Child, ExitCode},
    time::{Duration, Instant},
};

pub(super) fn run(setup: Result<Options, Failure>) -> Result<ExitCode, Failure> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([460., 368.])
        .with_min_inner_size([340., 228.]);
    if let Some(icon) = brand::mark() {
        viewport = viewport.with_icon(egui::IconData {
            rgba: icon.as_raw().to_vec(),
            width: icon.width() as u32,
            height: icon.height() as u32,
        });
    }
    let window = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    let exit = if setup.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };
    eframe::run_native(
        RECORDER,
        window,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            let settings = agent::settings_of(platform::process()).unwrap_or_default();
            let look = style::Look::of(
                &settings,
                (ctx.theme() == egui::Theme::Dark, style::system_reduced_motion()),
                ctx.pixels_per_point(),
            );
            let theme = style::theme(&settings, look.mode).unwrap_or_else(|_| style::built_in(&settings, look.mode));
            let styled = style::styled(&theme, ctx.pixels_per_point())?.typed(look.typography);
            ctx.set_fonts(style::fonts());
            ctx.set_global_style(style::egui_style(&styled.logical, &styled.logical_styles, look.reduced));
            Ok(Box::new(Panel {
                setup,
                progress: Progress::default(),
            }))
        }),
    )
    .map_err(failed)?;
    Ok(exit)
}

struct Panel {
    setup: Result<Options, Failure>,
    progress: Progress,
}

impl eframe::App for Panel {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let frame = egui::Frame::central_panel(ui.style()).inner_margin(20);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            egui::ScrollArea::vertical().show(ui, |ui| match &self.setup {
                Ok(options) => self.progress.show(ui, options),
                Err(error) => {
                    ui.heading("Recorder unavailable");
                    ui.label(&error.message);
                }
            });
        });
    }
}

#[derive(Default)]
struct Progress {
    child: Option<Child>,
    next: Option<Instant>,
    running: bool,
    stopping: bool,
    state: Value,
    recoverable: Option<PathBuf>,
    problem: Option<String>,
    resume: bool,
}

impl Progress {
    fn refresh(&mut self, options: &Options) -> Result<(), Failure> {
        let target = &options.target;
        let running = active(target)?;
        let mut state = if target.join(super::STATUS).try_exists().map_err(failed)? {
            status(target)?
        } else {
            Value::Null
        };
        if let Some(child) = &mut self.child {
            if let Some(exit) = child.try_wait().map_err(failed)? {
                self.child = None;
                if !exit.success() && state["error"].is_null() {
                    self.problem = Some(format!("The recorder exited unexpectedly ({exit})."));
                }
            } else if state["pid"] != child.id() {
                state = Value::Null;
            }
        }
        let running = running || self.child.is_some();
        if running {
            self.recoverable = None;
        } else if self.running || self.state != state {
            self.recoverable = state["id"]
                .as_u64()
                .filter(|_| !matches!(state["state"].as_str(), Some("saved" | "discarded" | "stopped")))
                .map(|id| target.join("sessions").join(id.to_string()))
                .filter(|session| session.join("native").is_file())
                .filter(|session| replay_io::written_campaigns(session).is_ok_and(|journals| !journals.is_empty()));
        }
        self.running = running;
        self.stopping &= self.running;
        self.state = state;
        Ok(())
    }

    fn show(&mut self, ui: &mut egui::Ui, options: &Options) {
        let interval = Duration::from_millis(500);
        ui.ctx().request_repaint_after(interval);
        let now = Instant::now();
        if self.next.is_none_or(|next| next <= now) {
            self.next = Some(now + interval);
            if let Err(error) = self.refresh(options) {
                self.problem = Some(error.message);
            }
        }
        let phase = self.state["state"].as_str();
        let title = match (self.running, phase) {
            (true, Some("saving")) => "Saving campaign",
            (true, _) if self.stopping => "Stopping recording",
            (true, Some("waiting")) => "Load a campaign in Hearts of Iron IV",
            (true, Some("recording")) => "Recording campaign",
            (true, _) => "Starting Hearts of Iron IV",
            (false, Some("saved")) => "Campaign saved",
            (false, Some("failed")) => "Recording stopped",
            (false, Some("discarded")) => "Recording discarded",
            (false, Some("starting" | "waiting" | "recording" | "saving")) => "Recording interrupted",
            (false, _) => "Record a campaign",
        };
        ui.heading(title);
        let report = summary(&options.target, &self.state);
        if let Some(date) = report["recording"]["last"]["date"].as_str() {
            ui.label(format!("Recorded through {date}"));
        }
        if let Some(missed) = self.state["missedHours"].as_u64().filter(|&n| n != 0) {
            ui.colored_label(ui.visuals().warn_fg_color, format!("Missed game hours: {missed}"));
        }
        if let Some(message) = self.problem.as_deref().or_else(|| self.state["error"].as_str()) {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        if self.running {
            ui.label("Closing this window keeps the recorder running. Open it again to stop and save.");
            let can_stop = !self.stopping && matches!(phase, Some("recording" | "waiting" | "starting"));
            let action = if phase == Some("recording") {
                "Stop and save"
            } else {
                "Stop recording"
            };
            if ui.add_enabled(can_stop, egui::Button::new(action)).clicked() {
                match stop(&options.target, &self.state, false) {
                    Ok(()) => self.stopping = true,
                    Err(error) => self.problem = Some(error.message),
                }
            }
        } else if let Some(session) = &self.recoverable {
            ui.label("BattlePlan can recover completed hours from the interrupted recording.");
            if ui.button("Recover recording").clicked() {
                self.started(options.recover(session));
            }
        } else {
            ui.label(
                "Keep Steam open. BattlePlan launches the native game and starts recording when you load a campaign.",
            );
            ui.checkbox(&mut self.resume, "Continue last save");
            if ui.button("Launch Hearts of Iron IV").clicked() {
                self.started(options.launch(self.resume));
            }
        }
        ui.separator();
        ui.strong("Recordings folder");
        ui.label(options.target.display().to_string());
        ui.separator();
        ui.label(native::COVERAGE);
    }

    fn started(&mut self, result: Result<Child, Failure>) {
        match result {
            Ok(child) => {
                self.child = Some(child);
                self.next = None;
                self.problem = None;
            }
            Err(error) => self.problem = Some(error.message),
        }
    }
}
