use crate::components::Kit;
use app_base::{
    brand,
    recorder::{Controller, REFRESH, Status, TITLE},
    style,
};
use app_state::settings::Settings;
use chrome_controls::{Availability, Button, Kind, Size};
use std::process::ExitCode;

pub fn run(
    setup: Result<impl Controller + 'static, String>,
    settings: Settings,
) -> Result<ExitCode, String> {
    let chrome = scene_style::FamilyStyles::at(scene_style::Scale::ONE).chrome;
    let scale = settings.typography.factor().max(1.0);
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([chrome.recorder_width * scale, chrome.recorder_height * scale])
        .with_min_inner_size([chrome.recorder_min_width, chrome.recorder_min_height]);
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
        TITLE,
        window,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            let look = style::Look::of(
                &settings,
                (
                    ctx.theme() == egui::Theme::Dark,
                    style::system_reduced_motion(),
                ),
                ctx.pixels_per_point(),
            );
            let theme = style::theme(&settings, look.mode)
                .unwrap_or_else(|_| style::built_in(&settings, look.mode));
            let styled = style::styled(&theme, ctx.pixels_per_point())?.typed(look.typography);
            ctx.set_fonts(style::fonts());
            ctx.set_global_style(style::egui_style(
                &styled.logical,
                &styled.logical_styles,
                look.reduced,
            ));
            Ok(Box::new(Panel {
                setup,
                resume: false,
                kit: Kit::new(&styled.logical, &styled.logical_styles, look.reduced),
            }))
        }),
    )
    .map_err(|error| error.to_string())?;
    Ok(exit)
}

struct Panel<T> {
    setup: Result<T, String>,
    resume: bool,
    kit: Kit,
}

impl<T: Controller> eframe::App for Panel<T> {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let kit = &self.kit;
        let frame = egui::Frame::central_panel(ui.style())
            .fill(kit.ink(kit.c.overlay_ground))
            .inner_margin(ui.spacing().window_margin);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = kit.c.notice_gap;
            egui::ScrollArea::vertical().show(ui, |ui| match &mut self.setup {
                Ok(controller) => {
                    ui.ctx().request_repaint_after(REFRESH);
                    match show(ui, kit, controller.status(), &mut self.resume) {
                        Some(Action::Launch) => controller.launch(self.resume),
                        Some(Action::Recover) => controller.recover(),
                        Some(Action::Stop) => controller.stop(),
                        None => {}
                    }
                }
                Err(error) => {
                    ui.heading("Recorder unavailable");
                    egui::CollapsingHeader::new("Details")
                        .default_open(true)
                        .show(ui, |ui| ui.monospace(error.as_str()));
                }
            });
        });
    }
}

enum Action {
    Launch,
    Recover,
    Stop,
}

fn show(ui: &mut egui::Ui, kit: &Kit, status: Status<'_>, resume: &mut bool) -> Option<Action> {
    let phase = status.phase;
    let title = match (status.running, phase) {
        (true, Some("saving")) => "Saving campaign",
        (true, _) if status.stopping => "Stopping recording",
        (true, Some("waiting")) => "Load a campaign in Hearts of Iron IV",
        (true, Some("recording")) => "Recording campaign",
        (true, _) => "Starting Hearts of Iron IV",
        (false, Some("saved")) => "Campaign saved",
        (false, Some("failed")) => "Recording stopped",
        (false, Some("discarded")) => "Recording discarded",
        (false, Some("starting" | "waiting" | "recording" | "saving")) => "Recording interrupted",
        (false, _) => "Record a campaign",
    };
    ui.label(kit.text(title, kit.c.heading_font, kit.c.overlay_ink));
    if let Some(date) = status.date {
        ui.label(format!("Recorded through {date}"));
    }
    if status.missed_hours != 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("Missed game hours: {}", status.missed_hours),
        );
    }
    if let Some(problem) = status.problem {
        let label = egui::RichText::new("Recorder error").color(ui.visuals().error_fg_color);
        ui.collapsing(label, |ui| ui.monospace(problem));
    }
    let (action, label, enabled) = if status.running {
        ui.label("Closing this window keeps the recorder running. Open it again to stop and save.");
        let can_stop =
            !status.stopping && matches!(phase, Some("recording" | "waiting" | "starting"));
        let label = if phase == Some("recording") {
            "Stop and save"
        } else {
            "Stop recording"
        };
        (Action::Stop, label, can_stop)
    } else if status.recoverable {
        ui.label("BattlePlan can recover completed hours from the interrupted recording.");
        (Action::Recover, "Recover recording", true)
    } else {
        ui.label("Keep Steam open. BattlePlan launches the native game and starts recording when you load a campaign.");
        let (_, changed) = chrome_controls::switch::switch_row(
            ui, &kit.c, &kit.tokens, "Continue last save", (*resume).into(), Availability::Open,
        );
        if let Some(value) = changed {
            *resume = value;
        }
        (Action::Launch, "Launch Hearts of Iron IV", true)
    };
    let button = Button::new(Kind::Primary, Size::Small, label)
        .held(Availability::held_if(!enabled, ""));
    let clicked = chrome_controls::press(ui, &kit.c, &kit.tokens, kit.density, &button).clicked();
    ui.separator();
    ui.collapsing("Recordings folder", |ui| {
        ui.monospace(status.folder.display().to_string());
    });
    ui.separator();
    ui.label(status.coverage);
    (enabled && clicked).then_some(action)
}
