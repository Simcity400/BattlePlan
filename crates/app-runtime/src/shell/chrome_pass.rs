use super::*;

pub(super) fn draw(shell: &mut Shell, dt: f64, focused: bool) -> egui::PlatformOutput {
    let events = std::mem::take(&mut shell.routing.chrome);
    shell.follow_map_still();
    let (export_preview, export_counts) = shell.export_shown();
    let export_encoder = shell.export_encoder.clone().flatten();
    let export_summary = shell.export_summary.as_ref().and_then(|(_, summary)| summary.clone());
    let encoders = shell.encoders_shown();
    let map = (!shell.app.map().closed()).then(|| shell.app.map().state().clone());
    shell.sweep_chrome_art();
    let header = shell.header_shown();
    if let Some((role, reader)) = shell.app.campaigns().shown_role().and_then(|role| shell.readers.get(&role).map(|reader| (role, Arc::clone(reader)))) {
        let key = (role, Arc::as_ptr(&reader) as usize, reader.content_generation());
        if shell.presets_loaded != Some(key) {
            if let Some(presets) = reader.cached_idea_presets() {
                shell.presets_loaded = Some(key);
                shell.app.set_recording_presets(presets);
            } else {
                shell.app.set_recording_presets(Vec::new());
                let editing = crate::arrange::editing(&shell.app).is_some();
                let staying = *shell.app.leaving() == app_state::leaving::Leaving::Staying;
                if staying
                    && shell.app.page() == Location::Analytics
                    && shell.presets_asked != Some(key)
                    && (editing || (shell.first_frame_drawn && !shell.first_pictures_pending()))
                    && let Some((_, branch)) = shell.app.campaigns().shown()
                {
                    shell.presets_asked = Some(key);
                    let ptr = Arc::as_ptr(&reader) as usize;
                    shell.caches_releasing.insert(ptr);
                    let branch_id = branch.id;
                    let reader_bg = Arc::clone(&reader);
                    shell.pool.run(
                        move || {
                            let presets = reader_bg.idea_presets(branch_id);
                            Done::IdeaPresets { key, presets }
                        },
                        move |_| Done::IdeaPresets { key, presets: Vec::new() },
                    );
                }
            }
        }
    } else if shell.presets_loaded.take().is_some() {
        shell.presets_asked = None;
        shell.app.set_recording_presets(Vec::new());
    }
    let active_playback = shell.app.sample().is_some_and(|sample| sample.playing)
        || matches!(shell.app.playback(), app_state::playback::Playback::Scrubbing { .. });
    if !shell.keep_shared_caches
        && *shell.app.leaving() == app_state::leaving::Leaving::Staying
        && shell.first_frame_drawn
        && !shell.first_pictures_pending()
        && shell.in_flight() == 0
        && !active_playback
    {
        let live_ptrs: std::collections::HashSet<usize> = shell.readers.values().map(|r| Arc::as_ptr(r) as usize).collect();
        shell.caches_releasing.retain(|ptr| live_ptrs.contains(ptr));
        let pending_release: Vec<(usize, Arc<Reader>)> = shell
            .readers
            .values()
            .filter(|r| r.has_content_caches())
            .filter_map(|r| {
                let ptr = Arc::as_ptr(r) as usize;
                shell.caches_releasing.insert(ptr).then(|| (ptr, Arc::clone(r)))
            })
            .collect();
        let release_art = shell.art.take_idle_caches();
        if !pending_release.is_empty() || release_art.is_some() {
            let ptrs: Vec<usize> = pending_release.iter().map(|(ptr, _)| *ptr).collect();
            let failed_ptrs = ptrs.clone();
            shell.pool.run(
                move || {
                    for (_, reader) in pending_release {
                        reader.release_content_caches();
                    }
                    drop(release_art);
                    engine_heap::return_freed();
                    Done::CachesReleased(ptrs)
                },
                move |_| Done::CachesReleased(failed_ptrs),
            );
        }
    }
    let feed_counts = match shell.app.frames() {
        app_state::frame::Frames::Open { placement, popover: app_state::frame::Popover::Settings, .. } => shell
            .app
            .pages()
            .placement(*placement)
            .filter(|placed| placed.view.kind == "event-feed")
            .and_then(|placed| {
                let role = shell.app.role_for(placed.reads);
                let reader = shell.readers.get(&role).map(Arc::clone)?;
                let (_, branch) = shell.app.campaigns().slot(role).and_then(app_state::session::Slot::shown)?;
                if let Some(cached) = reader.cached_feed_kind_counts(branch.id) {
                    return cached.ok().flatten();
                }
                let key = (role, Arc::as_ptr(&reader) as usize, branch.id);
                if shell.feed_counts_asked != Some(key) {
                    shell.feed_counts_asked = Some(key);
                    let branch_id = branch.id;
                    shell.pool.run(
                        move || Done::FeedCounts { key, result: reader.feed_kind_counts(branch_id) },
                        move |why| Done::FeedCounts { key, result: Err(why) },
                    );
                }
                None
            }),
        _ => None,
    };
    let on_diagnostics = shell.app.location() == Location::Settings(app_state::app::Section::About);
    shell.diagnostics_shown &= on_diagnostics;
    let diagnostics = on_diagnostics.then(|| shell.diagnostics());
    let (_, arrangement) = shell.shown_arrangement();
    let inset = crate::arrange::inset(shell.grid);
    let grid_height = arrangement.height;
    shell.dashboard.offer_views(match shell.app.frames() {
        app_state::frame::Frames::Open { placement, popover: app_state::frame::Popover::View, .. } => Some(*placement),
        _ => None,
    });
    for glide in shell.glides.values_mut() {
        if glide.held.is_none() && glide.drawn != glide.to {
            glide.advance(shell.chrome.layout_glide((shell.time - glide.since) as f32));
        }
    }
    let scale = (shell.pixels_per_point, shell.measures.header);
    let scrubbing = matches!(shell.app.playback(), app_state::playback::Playback::Scrubbing { .. });
    shell.seen.follow(&shell.dashboard, &shell.app, scale, feed_counts.as_ref(), shell.chrome.scrolling(), scrubbing, |widget| {
        shell.glides.get(&widget.placement).map_or_else(|| shell.dashboard.shown_rect(widget), |glide| shell.dashboard.scrolled(glide.drawn))
    });
    let tooltips = shell.tooltips();
    let row_choices = shell.row_choices();
    let export_choices = shell.export_choices();
    let aircraft_flags = shell.aircraft_pass(header.as_ref());
    let windows = if shell.details_shown() {
        let mut windows = shell.details.access(shell.app.details(), shell.pixels_per_point, &shell.reader_windows);
        windows.extend(shell.battles.access(shell.app.details(), shell.pixels_per_point));
        windows.extend(shell.games.access(shell.app.details(), shell.pixels_per_point));
        windows.extend(shell.leaders.access(shell.app.details(), shell.pixels_per_point));
        windows
    } else {
        Vec::new()
    };
    let inputs = ChromeInputs { export_preview, export_counts, export_encoder, export_summary, encoders, map, header, grid_height, inset, tooltips, row_choices, export_choices, diagnostics, windows, aircraft_flags };
    let zoom = zoom(&shell.app);
    shell.drawn_zoom = zoom;
    let (size, window_ppp) = (shell.size, shell.window_ppp);
    let out = shell.with_chrome_shown(&inputs, |chrome, shown| chrome.run(shown, events, size, window_ppp, zoom, dt, focused));
    shell.central = out.central;
    shell.follow_main_ground();
    shell.dashboard.scroll((out.scroll * shell.pixels_per_point).round(), &mut shell.renderer);
    if let Some(delay) = out.repaint {
        shell.due_for("chrome repaint", delay);
    } else if !shell.chrome.scrolling() && !scrubbing && (shell.seen.pending_access_sync() || shell.chrome.scrolled_this_frame()) {
        shell.due_for("scroll access sync", 0.0);
    }
    let mut queue = VecDeque::new();
    let mut lift = None;
    let mut dragged = None;
    let span = shell.chrome.timeline_span();
    if span != shell.app.timeline_span() {
        queue.push_back(AppEvent::TimelineSpan(span));
    }
    let focus = shell.app.input().focus();
    match out.typing.map(Surface::Text) {
        Some(field) if focus != field => queue.push_back(AppEvent::Input(InputEvent::Focus(field))),
        None if matches!(focus, Surface::Text(_)) => queue.push_back(AppEvent::Input(InputEvent::Focus(Surface::Chrome))),
        _ => {}
    }
    if out.speed_keys != shell.app.input().speed_keys() {
        queue.push_back(AppEvent::Input(InputEvent::SpeedKeys(out.speed_keys)));
    }
    if out.typing != shell.typing {
        shell.typing = out.typing;
        if out.typing == Some(app_state::input::Field::Search) {
            queue.push_back(AppEvent::Library(LibraryEvent::Refresh));
        }
    }
    let nav_before = (shell.app.location(), shell.app.page(), shell.app.pages().shown().clone());
    for act in out.acts {
        match act {
            Act::App(event) => {
                shell.act(*event);
                shell.redraw = true;
            }
            Act::AgentStop => {
                shell.agent_stop = true;
                shell.agent = None;
            }
            Act::RetryMap => shell.act(AppEvent::Map(shell.app.map_place().unwrap_or(MapSurface::Page), MapEvent::Retry)),
            Act::RetryCountries => {
                let role = match shell.app.frames() {
                    app_state::frame::Frames::Open { placement, popover: app_state::frame::Popover::Countries, .. } => shell.app.pages().placement(*placement).map(|placed| shell.app.role_for(placed.reads)),
                    _ => shell.app.campaigns().shown_role(),
                };
                if let Some(role) = role {
                    shell.countries_failed.remove(&role);
                    if let Some(reader) = shell.readers.get(&role) {
                        reader.forget_failed_countries();
                    }
                }
                shell.act(AppEvent::Library(LibraryEvent::Refresh));
                shell.redraw = true;
            }
            Act::ListFonts => {
                if matches!(shell.installed, Installed::Unasked) {
                    shell.installed = Installed::Listing;
                    shell.pool.run(|| Done::Fonts(Some(scene_text::Catalogue::system())), |why| panicked("font list", why, Done::Fonts(None)));
                }
            }
            Act::CopyDiagnostics => {
                let text = shell.diagnostics();
                shell.chrome.context().copy_text(text.clone());
                shell.copied = Some(text);
            }
            Act::CopyText(text) => {
                shell.chrome.context().copy_text(text.clone());
                shell.copied = Some(text);
            }
            Act::RefreshVisualMods => shell.follow_visual_mods(true),
            Act::ShowDetail(detail) => {
                shell.detail_modal = Some(detail);
                shell.redraw = true;
            }
            Act::CloseDetail => {
                shell.detail_modal = None;
                shell.redraw = true;
            }
            Act::CloseIconMenu => {
                shell.icon_menu = None;
                shell.redraw = true;
            }
            Act::StaleActivation => {
                shell.announcement = Some(crate::access::STALE.into());
                shell.redraw = true;
            }
            Act::FocusWidget { placement } => queue.push_back(AppEvent::Input(InputEvent::Focus(Surface::Widget(placement)))),
            Act::KeysInto { into, back } => {
                queue.push_back(AppEvent::Input(InputEvent::Focus(into)));
                if let Surface::Widget(placement) = into {
                    if back && shell.map_tile(placement) {
                        shell.map.enter(true);
                    } else {
                        shell.widget_tab(placement, back);
                    }
                }
                if let Surface::Map(_) = into {
                    shell.map.enter(back);
                }
                shell.redraw = true;
            }
            Act::MapAccess(request) => shell.map.input(egui::Event::AccessKitActionRequest(request)),
            Act::FocusDetail { id } => shell.act(AppEvent::Details(DetailsEvent::Raise(id))),
            Act::StepDetail { id, key, by } => {
                if shell.battles.hit_of(id, key) == Some(crate::details::battle::Hit::Scrub) {
                    if let Some(held) = shell.battles.get_mut(id) {
                        held.focus = Some(crate::details::battle::Hit::Scrub);
                        held.key(if by > 0 { egui::Key::ArrowRight } else { egui::Key::ArrowLeft }, false, false);
                    }
                    shell.redraw = true;
                }
            }
            Act::ActivateDetail { id, key } => {
                if let Some(hit) = shell.battles.hit_of(id, key) {
                    shell.press_battle(id, hit);
                } else if let Some(hit) = shell.leaders.hit_of(id, key) {
                    shell.press_leader(id, hit);
                } else if let Some(part) = shell.details.part_of(id, key) {
                    shell.press_detail(id, part);
                } else if let Some(hit) = shell.games.hit_of(id, key) {
                    shell.press_game(id, hit, None, egui::Modifiers::NONE);
                }
            }
            Act::Aircraft(action) => {
                if shell.aircraft.apply(action) {
                    shell.redraw = true;
                }
            }
            Act::Lifted(lifted) => lift = Some(lifted),
            Act::Dragged { placement, travel, resizing } => dragged = Some((placement, travel, resizing)),
            Act::Window(ask) => shell.window_asks.push(ask),
            Act::Announce(text) => {
                shell.announcement = Some(text);
                shell.redraw = true;
            }
            Act::PreviewClick(pos) => {
                if let Some(preview) = shell.chrome.catalogue_previews().iter().find(|preview| preview.clip.contains(pos) && preview.rect.contains(pos)) {
                    let point = scene_marks::Point::new(pos.x * shell.pixels_per_point, pos.y * shell.pixels_per_point);
                    let cx = widget_core::Ctx::new(&shell.tokens, &shell.styles, &*shell.text, shell.revision).with_art(&shell.art);
                    shell.dashboard.click_preview(preview.placement, point, &cx);
                    shell.redraw = true;
                }
            }
            Act::ActivateWidget { placement, key, stamp: _ } => {
                if let Some(at) = shell.dashboard.widgets().iter().position(|widget| widget.placement == placement) {
                    let collected = shell.collected();
                    let cx = widget_core::Ctx::new(&shell.tokens, &shell.styles, &*shell.text, shell.revision).with_art(&shell.art).withholding(shell.withheld_details()).collecting(&collected);
                    let intents = shell.dashboard.activate(at, &cx, key);
                    shell.redraw = true;
                    shell.keep_table();
                    shell.intents(Some(at), intents);
                }
            }
            Act::PickTheme => {
                let picker = shell.picker(false);
                shell.pool.run(move || Done::Chosen { job: crate::io::pick_file(picker, crate::settings_page::IMPORT_THEME, "json").map(|from| app_state::files::Job::ImportTheme { from }) }, |why| panicked("file picker", why, Done::Chosen { job: None }));
            }
            Act::PickImage(use_for) => {
                let picker = shell.picker(false);
                shell.pool.run(
                    move || Done::Chosen { job: crate::io::pick_file(picker, crate::settings_page::STORE_IMAGE, "png").map(|from| app_state::files::Job::StoreImage { from, use_for }) },
                    |why| panicked("file picker", why, Done::Chosen { job: None }),
                );
            }
            Act::ForgetImage(name) => {
                let draft = shell.app.theme().draft().is_some_and(|draft| draft.images().any(|held| held == name));
                if !draft && !shell.app.settings().value().uses_image(&name) {
                    let data = shell.folders.data.clone();
                    shell.saves.run_named("theme image removed".to_owned(), move || Done::Forgotten(crate::theme_file::forget(&data, &name)), |why| Done::Forgotten(Err(why)));
                }
            }
            Act::PickExport(theme) => {
                let name = format!("{}.json", theme.name);
                let picker = shell.picker(true);
                shell.pool.run(move || Done::Chosen { job: crate::io::pick_save(picker, crate::settings_page::EXPORT_THEME, &name).map(|to| app_state::files::Job::ExportTheme { theme, to }) }, |why| panicked("file picker", why, Done::Chosen { job: None }));
            }
            Act::UpdateAndReopen(role) => {
                use app_state::update::{Offer, Updating};
                let (Updating::Downloaded { version, offer: Offer::Update }
                    | Updating::InstallFailed { version, offer: Offer::Update, .. }) = shell.app.update().state() else { continue };
                let Some(app_state::session::Campaign::Failed { path, why, .. }) = shell.app.campaigns().slot(role).map(app_state::session::Slot::state) else { continue };
                if crate::io::open_failure(why) == crate::io::OpenFailure::NewerFormat {
                    let request = (version.clone(), path.clone());
                    shell.act(AppEvent::Leave(app_state::leaving::Leave::Restart));
                    if matches!(shell.app.leaving(), app_state::leaving::Leaving::Asking { .. }) {
                        shell.updates.reopen = Some(request);
                    }
                }
            }
            Act::PickRecording { replace_failed } => {
                let replace_failed = replace_failed.and_then(|role| Some((role, shell.app.campaigns().slot(role)?.path()?.clone())));
                let picker = shell.picker(false);
                shell.pool.run(
                    move || Done::PickedRecording {
                        path: crate::io::pick_file(picker, crate::chrome::OPEN_RECORDING, replay_files::recording_files::EXTENSION),
                        replace_failed,
                    },
                    |why| panicked("file picker", why, Done::PickedRecording { path: None, replace_failed: None }),
                );
            }
            #[cfg(windows)]
            Act::OpenRecorder => shell.pool.run(|| Done::RecorderPanel(crate::recorder_launch::open_panel()), |why| Done::RecorderPanel(Err(why))),
            Act::PickFolder(folder) => shell.pick_folder(folder),
            Act::PickEncoder => {
                let picker = shell.picker(false);
                shell.pool.run(move || Done::EncoderPicked(crate::io::pick_program(picker, crate::settings_page::FFMPEG_PATH)), |why| panicked("file picker", why, Done::EncoderPicked(None)));
            }
            Act::DetectFolders => {
                let config_dir = shell.folders.documents.settings.parent().map(Path::to_path_buf);
                let explicit_data = shell.folders.explicit_data;
                shell.pool.run(
                    move || {
                        let found = if explicit_data {
                            config_dir.as_deref().map(crate::detect::from_content_json).unwrap_or_default()
                        } else {
                            crate::detect::detect_folders(config_dir.as_deref())
                        };
                        Done::Detected(found)
                    },
                    |why| panicked(DETECT, why, Done::Detected(crate::detect::Detected::default())),
                );
            }
        }
    }
    if lift != shell.lift {
        shell.lift = lift;
        shell.redraw = true;
    }
    if dragged != shell.dragged {
        shell.dragged = dragged;
        shell.redraw = true;
    }
    let width = crate::arrange::grid_width(out.central.width(), shell.grid) as u32;
    queue.push_back(AppEvent::Width(width));
    shell.drain(queue);
    shell.sync_widget_focus();
    shell.sync_widget_open();
    let nav_after = (shell.app.location(), shell.app.page(), shell.app.pages().shown().clone());
    if nav_after != nav_before {
        shell.glides.clear();
        let zoom_after = super::zoom(&shell.app);
        shell.drawn_zoom = zoom_after;
        let (size, window_ppp) = (shell.size, shell.window_ppp);
        shell.with_chrome_shown(&inputs, |chrome, shown| chrome.refresh_layout(shown, size, window_ppp, zoom_after));
    }
    out.platform
}
