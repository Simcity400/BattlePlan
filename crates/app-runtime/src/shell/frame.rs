use super::*;

pub(super) fn draw(shell: &mut Shell, input: FrameInput, target: Option<&wgpu::Texture>) -> FrameOutput {
    shell.passes.begin();
    let _in = InFrame::enter();
    let _unheld = shell.app.campaigns().shown_role().and_then(|role| shell.readers.get(&role)).map(|reader| reader.unheld.enter());
    if target.is_some() {
        shell.counts.frames += 1;
    }
    let dt = shell.resting + input.dt;
    shell.time += input.dt;
    shell.renderer.set_clock(shell.time);
    shell.renderer.set_page_cache_enabled(true);
    engine_heap::collect_periodic();
    shell.redraw = false;
    shell.deadline = f64::INFINITY;
    shell.window_ppp = input.pixels_per_point;
    let room = shell.size.map(|side| (side as f32 / input.pixels_per_point).floor() as u32);
    shell.drain([AppEvent::Room(room)].into());
    shell.set_interface_scale(input.pixels_per_point * zoom(&shell.app));
    shell.follow_dev_styles();
    shell.restyle();
    if !shell.visible {
        shell.visible = true;
        shell.drain([AppEvent::Visible(true)].into());
    }
    shell.replies();
    if !shell.first_frame_drawn && shell.held_pool.is_none() {
        shell.await_startup_open_and_list();
    }
    crate::native::show_hidden(shell.app.settings().value().show_hidden);
    shell.follow_rewritten();
    shell.dashboard.offer();
    let step = scene_style::first_step(input.dt);
    let ticks = |seconds: f64| AppEvent::Tick(if input.clock_held { 0.0 } else { seconds });
    let rested = shell.rested();
    shell.drain([rested, ticks(input.dt - step)].into());
    if shell.details_shown() {
        shell.battles.advance(dt - step, input.clock_held);
    }
    shell.drain(input.app.into());
    shell.routing.typed_key = None;
    shell.routing.shortcut_text = None;
    shell.routing.copied_key = false;
    let mut coalesced: Vec<egui::Event> = Vec::with_capacity(input.events.len());
    for event in input.events {
        if matches!(event, egui::Event::PointerMoved(_)) && matches!(coalesced.last(), Some(egui::Event::PointerMoved(_))) {
            *coalesced.last_mut().expect("non-empty") = event;
        } else {
            coalesced.push(event);
        }
    }
    for event in coalesced {
        shell.route(event);
    }
    let scale = shell.window_ppp * zoom(&shell.app);
    if scale != shell.pixels_per_point {
        shell.set_interface_scale(scale);
        shell.restyle();
    }
    if std::mem::take(&mut shell.refreshes) > 0 {
        shell.watched += 1;
        shell.drain([AppEvent::Library(LibraryEvent::Refresh)].into());
    }
    if !shell.moved.is_empty() {
        shell.watched += 1;
        let moved = std::mem::take(&mut shell.moved);
        shell.drain([AppEvent::Library(LibraryEvent::Moved(moved))].into());
    }
    shell.clock_held = input.clock_held;
    shell.drain([ticks(step)].into());
    if !shell.first_frame_drawn && shell.held_pool.is_none() {
        shell.await_startup_header_and_groups();
    }
    if !shell.first_frame_drawn && let Some((_, reader)) = shell.country_scope() {
        shell.install_prewarmed_art(&reader);
    }
    shell.passes.end(Pass::Intake);
    let out = dashboard_base::stamps::first_span("first paint: chrome", || chrome_pass::draw(shell, dt, input.focused));
    shell.passes.end(Pass::Chrome);
    shell.follow_resources();
    shell.follow_game_settings();
    shell.follow_visual_mods(false);
    let sample = shell.drawn_sample();
    let location = shell.app.page();
    shell.battles_pass(step, input.clock_held);
    let borrow = if shell.details_shown() { shell.battles.borrow_map(shell.app.details()) } else { app_state::map::Borrow::None };
    if borrow != shell.app.map_borrowed() {
        shell.drain([AppEvent::MapBorrowed(borrow)].into());
    }
    shell.hover_reads_pass();
    shell.games_pass();
    shell.stage_pass();
    shell.leaders_pass();
    shell.reader_windows_pass();
    let lend = if shell.details_shown() { shell.battles.lend(shell.app.details()) } else { None };
    shell.passes.end(Pass::Panes);
    shell.keys_pass();
    shell.follow_map_tiles();
    let place = shell.app.map_place();
    let tile = match place {
        Some(MapSurface::Widget(id)) => shell.tile_area(id).map(|area| (id, area)),
        _ => None,
    };
    match (place, lend.as_ref(), tile) {
        (Some(MapSurface::PopOut), _, _) => shell.take_back_map(),
        (_, Some(lend), _) => shell.map_pass(sample, input.focused, MapAt::Lend(lend)),
        (Some(MapSurface::Page), None, _) => shell.map_pass(sample, input.focused, MapAt::Page),
        (Some(MapSurface::Widget(_)), None, Some((id, area))) => {
            let follows_main = shell.tile_follows_main(id);
            let sample = sample.map(|sample| shell.tile_sample(id, sample));
            shell.map_pass(sample, input.focused, MapAt::Tile { area, follows_main });
        }
        _ => {
            shell.take_back_map();
            shell.map.release_input();
            if shell.battles.waiting(crate::details::battle::MAP_WAITS) {
                shell.map_settle(sample);
            }
        }
    }
    shell.passes.end(Pass::Map);
    let analytics = location == Location::Analytics && sample.is_some();
    if analytics && let Some(sample) = sample {
        dashboard_pass::draw(shell, &sample, dt);
        if !shell.first_frame_drawn && shell.held_pool.is_none() && tile.is_none() && lend.is_none() {
            shell.follow_map_tiles();
            if let Some(MapSurface::Widget(id)) = shell.app.map_place()
                && let Some(area) = shell.tile_area(id)
            {
                let follows_main = shell.tile_follows_main(id);
                let tile_sample = shell.tile_sample(id, sample);
                let deadline = std::time::Instant::now() + shell.answer_wait.unwrap_or(std::time::Duration::from_secs(5));
                loop {
                    shell.map_framed = f64::NEG_INFINITY;
                    shell.map_pass(Some(tile_sample), input.focused, MapAt::Tile { area, follows_main });
                    shell.follow_map_tiles();
                    let ready = shell.map.refused.is_some()
                        || !shell.map.is_open()
                        || (!shell.map.loading()
                            && matches!(shell.map.showing().and_then(|s| s.shown), Some((_, shown_h, false)) if shown_h == tile_sample.hour()))
                        || !matches!(shell.app.map_place(), Some(MapSurface::Widget(now)) if now == id)
                        || shell.app.map_shows(MapSurface::Widget(id)) != app_state::map::Shows::Live;
                    if ready || std::time::Instant::now() >= deadline {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                shell.refresh_dashboard_art(&sample);
                if shell.dashboard.visible() > 0 && !shell.first_pictures_pending() {
                    dashboard_base::stamps::first("every visible widget at the hour");
                }
            }
        }
        if !shell.first_frame_drawn && let Some((_, reader)) = shell.country_scope() {
            let art_rev = widget_core::ArtAtlas::revision(&shell.art);
            shell.art_pass(&reader);
            if widget_core::ArtAtlas::revision(&shell.art) != art_rev {
                shell.refresh_dashboard_art(&sample);
            }
        }
        if shell.dashboard.stats.models > 0 {
            dashboard_base::stamps::first("first model built");
        }
        shell.redraw |= shell.dashboard.patched || shell.dashboard.turning() || shell.renderer.waving();
        if sample.playing && shell.trace {
            let held = (0..shell.dashboard.widgets().len()).filter(|at| matches!(shell.dashboard.body(*at), Some(widget_core::Body::Held { .. }))).count();
            shell.held_frames.push(u32::try_from(held).unwrap_or(u32::MAX));
        }
        let timed = shell.dashboard.timed();
        let now = shell.time;
        shell.timed_since.retain(|placement, _| timed.contains(placement));
        for placement in timed {
            shell.timed_since.entry(placement).or_insert(now);
        }
        let delays = shell.measures.frame_states;
        if let Some(next) = shell.timed_since.values().flat_map(|since| delays.map(|delay| since + delay)).filter(|at| *at > now).reduce(f64::min) {
            shell.due_for("widget timer", next - now);
        }
        if let Some(after) = shell.dashboard.due() {
            shell.due_for("widget motion", f64::from(after));
        }
        shell.passes.end(Pass::Dashboard);
    }
    if !shell.analytics_refreshes.is_empty() {
        let map_busy = (shell.app.page() == Location::Map || shell.app.map_place().is_some())
            && (shell.app.sample().is_some_and(|sample| sample.playing)
                || matches!(shell.app.playback(), app_state::playback::Playback::Scrubbing { .. }));
        let idle_for_refresh = shell.first_frame_drawn
            && !map_busy
            && !shell.map.loading()
            && !shell.map.showing().is_some_and(|s| matches!(s.shown, Some((_, _, true))))
            && !shell.first_pictures_pending()
            && shell.opening.is_empty()
            && !shell.dashboard.turning()
            && matches!(shell.app.export().state(), app_state::export::Exporting::Idle)
            && shell.live_tables.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0
            && shell.live_windows.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0
            && shell.live_walked.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0;
        if idle_for_refresh {
            shell.start_next_refresh();
        }
    }
    if shell.opening.values().any(|entry| entry.latest.is_some()) || !shell.analytics_refreshes.is_empty() {
        shell.due_for("updating recording", 0.05);
    }
    if let Some(after) = shell.app.leaving().due() {
        shell.due_for("closing deadline", after);
    }
    if let app_state::frame::Frames::Undoable { left, .. } = shell.app.frames() {
        let to_next = left.fract();
        shell.due_for("undo countdown", if to_next > 0.0 { to_next } else { left.min(1.0) });
    }
    shell.details_pass(location, dt);
    shell.see_windows();
    if shell.details_shown()
        && let Some(after) = shell.games.due()
    {
        shell.due_for("game window tooltip", after.as_secs_f64());
    }
    if let Some(after) = shell.stage.due() {
        shell.due_for("battle window tooltip", after.as_secs_f64());
    }
    shell.passes.end(Pass::Details);
    dashboard_base::stamps::first_span("first paint: frame scenes", || {
        shell.paint_frame(dt);
        if !shell.first_frame_drawn && shell.held_pool.is_none() && !shell.frame_wants.is_empty()
            && let Some((_, reader)) = shell.country_scope()
        {
            let art_rev = widget_core::ArtAtlas::revision(&shell.art);
            shell.art_pass(&reader);
            if widget_core::ArtAtlas::revision(&shell.art) != art_rev {
                shell.paint_frame(0.0);
            }
        }
        shell.paint_page(shell.size, shell.pixels_per_point);
        shell.paint_menus(FullScreen::Main, shell.size, shell.pixels_per_point);
    });
    shell.usage_pass();
    shell.dashboard.raise_previews(&mut shell.renderer);
    if let Some(target) = target {
        let map_clip = shell.map_clip();
        dashboard_base::stamps::first_span("first paint: draw", || shell.draw(target, map_clip, analytics || location == Location::Simulator));
    }
    shell.restyle();
    shell.passes.end(Pass::Draw);
    let frame_cpu_ns = shell.passes.frame_ns();
    if target.is_some() {
        shell.prewarmed.clear();
        shell.prewarmed_art = None;
        shell.find_last_resort_fonts();
        shell.first_frame_drawn = true;
        dashboard_base::stamps::first("first frame drawn");
    }
    shell.follow_dev_session();
    let mode = format!("{}/{}", if location == Location::Map { "map" } else { "dashboard" }, if sample.is_some_and(|sample| sample.playing) { "playing" } else { "paused" });
    let entry = shell.meter.entry(mode).or_default();
    *entry = (entry.0 + 1, entry.1 + frame_cpu_ns, entry.2.max(frame_cpu_ns));
    let mut out = out;
    if analytics && out.cursor_icon == egui::CursorIcon::Default && shell.dashboard.column_resize_cursor() {
        out.cursor_icon = egui::CursorIcon::ResizeHorizontal;
    }
    if matches!(shell.app.map_place(), Some(MapSurface::Page | MapSurface::Widget(_))) && out.cursor_icon == egui::CursorIcon::Default {
        out.cursor_icon = shell.map_cursor;
    }
    if !shell.keep_shared_caches
        && !matches!(shell.app.playback(), app_state::playback::Playback::Scrubbing { .. })
        && shell.last_trim.elapsed() >= std::time::Duration::from_millis(1000)
    {
        shell.last_trim = std::time::Instant::now();
        engine_heap::return_freed();
        recording::spawn_broadcast_workers(engine_heap::return_freed);
        dashboard_engine::spawn_broadcast_workers(engine_heap::return_freed);
    }
    FrameOutput { exit: shell.exit, platform: Some(out) }
}
