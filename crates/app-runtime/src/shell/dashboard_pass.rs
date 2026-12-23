use super::*;

pub(super) fn draw(shell: &mut Shell, sample: &playback_clock::Sample, dt: f64) {
    let Some((role, recording, branch)) = shell
        .app
        .campaigns()
        .shown_role()
        .and_then(|role| shell.app.campaigns().shown().map(|(recording, branch)| (role, recording.id.clone(), branch.clone())))
    else {
        return;
    };
    let Some(reader) = shell.readers.get(&role).map(Arc::clone) else { return };
    let area = pixels(shell.central, shell.pixels_per_point);
    let (arrangement_version, arrangement) = shell.shown_arrangement();
    let ppp = shell.pixels_per_point;
    let inset = crate::arrange::inset(shell.grid);
    let rects_key = (arrangement_version, area, ppp.to_bits());
    let base_rects = if let Some((ptr, a, p, cached)) = &shell.rects_cache
        && (*ptr, *a, *p) == rects_key
    {
        cached
    } else {
        let (gx, gy) = (area.x0 + inset * ppp, area.y0);
        let placed = |r: app_state::layout::Rect| scene_marks::Rect::new((gx + r.x * ppp).round(), (gy + r.y * ppp).round(), (gx + (r.x + r.w) * ppp).round(), (gy + (r.y + r.h) * ppp).round());
        let rects = arrangement.widgets.iter().map(|arranged| (arranged.id, placed(arranged.rect))).collect();
        shell.rects_cache = Some((rects_key.0, rects_key.1, rects_key.2, rects));
        &shell.rects_cache.as_ref().expect("just cached").3
    };
    let edit = crate::arrange::editing(&shell.app);
    let expansion = shell.chrome.expansion().filter(|expansion| edit.is_none() && base_rects.contains_key(&expansion.placement));
    let picking = matches!(edit, Some((_, app_state::pages::Panel::Picker { .. }))) || !shell.chrome.catalogue_previews().is_empty();
    let gliding = edit.is_some() && !picking;
    let stacks = shell.app.pages().placements().iter().any(|placement| placement.stack.len() > 1);
    let mut owned_rects = (expansion.is_some() || picking || stacks).then(|| base_rects.clone());
    let tile = expansion.and_then(|expansion| owned_rects.as_ref()?.get(&expansion.placement).copied());
    let (edge, offset) = (inset * ppp, shell.dashboard.offset());
    let full = scene_marks::Rect::new(area.x0 + edge, area.y0 + offset, area.x1 - edge, area.y1 + offset).round();
    shell.expanded_plate(expansion.filter(|_| tile.is_some()), full);
    let solo = if let Some(expansion) = expansion
        && let Some(rects) = owned_rects.as_mut()
        && let Some(tile) = tile
    {
        let at = |from: f32, to: f32| (from + (to - from) * expansion.grow).round();
        let viewport = scene_marks::Rect::new(at(tile.x0, full.x0), at(tile.y0, full.y0), at(tile.x1, full.x1), at(tile.y1, full.y1));
        let layout = scene_marks::Rect::from_size(viewport.x0, viewport.y0, full.width(), full.height());
        rects.insert(expansion.placement, layout);
        if shell.raised != Some(expansion.placement) {
            shell.dashboard.raise(expansion.placement, &mut shell.renderer);
        }
        Some(crate::dashboard::Solo { placement: expansion.placement, others: expansion.others, viewport })
    } else {
        None
    };
    shell.raised = expansion.map(|expansion| expansion.placement);
    shell.dashboard.set_solo(solo, &mut shell.renderer);
    if gliding {
        let mut moving = owned_rects.take().unwrap_or_else(|| shell.rects_cache.as_ref().expect("cached above").3.clone());
        shell.glide(&mut moving, ppp);
        owned_rects = Some(moving);
    } else {
        shell.glides.clear();
    }
    let picked = match shell.app.frames() {
        app_state::frame::Frames::Open { popover: app_state::frame::Popover::Countries, placement, .. } => shell.app.pages().placement(*placement).map(|placed| placed.reads),
        _ => None,
    };
    let grouped: std::collections::BTreeSet<Role> = {
        let catalogue = shell.app.pages().catalogue();
        let base = shell.app.pages().placements();
        let extra = if picking {
            shell.chrome
                .catalogue_previews()
                .iter()
                .filter_map(|shown| catalogue.placement(&shown.view, shown.placement, None))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        base.iter()
            .chain(&extra)
            .filter(|placement| crate::groups::wants(catalogue, placement))
            .map(|placement| placement.reads)
            .chain(picked)
            .map(|reads| shell.app.role_for(reads))
            .collect()
    };
    for wanted in &grouped {
        shell.ask_groups(*wanted);
    }
    let compared = shell.compared_tracks(role);
    let mut sources = BTreeMap::new();
    let tracks = std::iter::once((role, 0)).chain(compared.iter().filter_map(|track| Some((track.role, track.offset?))));
    for (assigned, offset) in tracks {
        let hour = sample.hour().saturating_add(offset);
        if let Some(source) = shell.dashboard_source(assigned, hour, grouped.contains(&assigned)) {
            sources.insert(assigned, source);
        }
    }
    let mut clips = BTreeMap::new();
    let panes = match owned_rects.as_mut() {
        Some(rects) if stacks => shell.stack_panes(rects),
        _ => Vec::new(),
    };
    let placements: std::borrow::Cow<'_, [app_state::layout::Placement]> = if !panes.is_empty() && !picking {
        let mut list = shell.app.pages().placements().to_vec();
        list.extend(panes);
        std::borrow::Cow::Owned(list)
    } else if picking {
        let mut list = shell.app.pages().placements().to_vec();
        list.extend(panes);
        for shown in shell.chrome.catalogue_previews() {
            if let Some(preview) = shell.app.pages().catalogue().placement(&shown.view, shown.placement, None) {
                list.push(preview);
                clips.insert(shown.placement, (pixels(shown.clip, ppp), shown.opacity));
                if let Some(rects) = owned_rects.as_mut() {
                    rects.insert(shown.placement, pixels(shown.rect, ppp));
                }
            }
        }
        std::borrow::Cow::Owned(list)
    } else {
        std::borrow::Cow::Borrowed(shell.app.pages().placements())
    };
    let drawn_by = shell.dashboard.drawn_by();
    let placements: std::borrow::Cow<'_, [app_state::layout::Placement]> = if drawn_by.is_empty() {
        placements
    } else {
        let drawn = |placement: &app_state::layout::Placement| drawn_by.iter().find(|(id, _)| *id == placement.id).and_then(|(_, step)| crate::catalogue::drawn(shell.app.pages().catalogue(), placement, step.view.as_ref()?));
        std::borrow::Cow::Owned(placements.iter().map(|placement| drawn(placement).unwrap_or_else(|| placement.clone())).collect())
    };
    let settled = expansion.filter(|expansion| expansion.grow >= 1.0 && expansion.others <= 0.0).map(|expansion| (expansion.placement, (full.width() as u32, full.height() as u32)));
    shell.room = match (settled, shell.room) {
        (Some((placement, area)), Some(held)) if (held.0, held.1) == (placement, area) => Some(held),
        (Some((placement, area)), _) => shell.dashboard.rows_in(placement).map(|rows| (placement, area, rows)),
        (None, _) => None,
    };
    let room = shell.room.map(|(placement, _, rows)| (placement, rows));
    let catalogue = shell.app.pages().catalogue();
    let editing = crate::arrange::editing(&shell.app).is_some();
    let expanded = shell.app.expanded();
    let cut = match shell.app.map_place() {
        Some(MapSurface::Widget(id)) if shell.map.pane_cut() && expanded != Some(id) => Some(id),
        _ => None,
    };
    let shown = crate::dashboard::Shown {
        widgets: &catalogue.widgets,
        icons: &shell.app.settings().value().widget_icons,
        country_colours: shell.app.notes().value().country_colours(&recording),
        placements: &placements,
        page: shell.app.pages().shown(),
        recording: &recording,
        role,
        branch: branch.id,
        extent: branch.extent,
        revision: shell.revision,
        sources: &sources,
        editing,
        expanded,
        cut,
        room,
        compared: &compared,
    };
    let rects = owned_rects.as_ref().unwrap_or_else(|| &shell.rects_cache.as_ref().expect("cached above").3);
    let header_reads = shell.header_reads(&placements);
    let held_layout = shell.dashboard.holds(&shown);
    let mut same_headers = header_reads == shell.header_reads;
    if held_layout && !same_headers {
        let shown = shell.dashboard.shown();
        let measures: Vec<_> = placements.iter().map(|placement| {
            let options = shown.and_then(|held| held.effective_options.get(&placement.id));
            shell.header_choice(placement, options)
        }).collect();
        if measures == shell.header_measures {
            shell.header_reads = header_reads.clone();
            same_headers = true;
        }
    }
    if held_layout && same_headers {
        shell.dashboard.show_held(rects, area, arrangement.height * ppp, &mut shell.renderer);
    } else {
        let source = |placement: &app_state::layout::Placement| sources.get(&shell.app.role_for(placement.reads));
        let (effective_options, mut presentations, unavailable, waiting) = crate::export::presented(catalogue, &placements, source, editing);
        crate::export::with_icons(&mut presentations, &placements, &shell.app.settings().value().widget_icons);
        for (id, presentation) in presentations.iter_mut().filter(|_| !editing) {
            let expand = if expanded == Some(*id) { widget_core::Expand::Restore } else { widget_core::Expand::Expand };
            presentation.expand = Some(expand);
            presentation.expand_key = app_state::keys::expand_key(shell.app.keymap(), expand == widget_core::Expand::Restore).map(|chord| chord.to_string());
            presentation.room = room.filter(|(placement, _)| placement == id).map(|(_, rows)| rows);
            if cut == Some(*id) {
                presentation.counted = shell.map.pane_cut_foot();
            }
        }
        for (id, presentation) in presentations.iter_mut() {
            if let Some((_, step)) = drawn_by.iter().find(|(drawn, _)| drawn == id) {
                presentation.views = None;
                presentation.country = None;
                presentation.dated = step.view.as_ref().is_some_and(|sibling| sibling.hour.is_some());
            } else {
                presentation.over_time = shell.app.pages().placement(*id).and_then(|entry| crate::catalogue::over_time(&entry.view)).map(|view| view.view);
            }
        }
        for (_, presentation) in presentations.iter_mut().filter(|(id, _)| crate::dashboard::stack_owner(**id).is_some()) {
            presentation.pane = true;
            presentation.icon = None;
            presentation.expand = None;
            presentation.expand_key = None;
            presentation.views = None;
        }
        let mut header_measures = Vec::with_capacity(placements.len());
        for placement in placements.iter() {
            let choice = shell.header_choice(placement, effective_options.get(&placement.id));
            if let Some((label, flag)) = &choice && let Some(presentation) = presentations.get_mut(&placement.id) {
                presentation.measure = Some(label.clone());
                presentation.measure_flag = flag.clone();
            }
            header_measures.push(choice);
        }
        shell.header_reads = header_reads;
        shell.header_measures = header_measures;
        for placement in placements.iter() {
            let app_state::layout::Reads::Role(other) = placement.reads else { continue };
            let Some(track) = compared.iter().find(|track| track.role == other && other != role) else { continue };
            if let Some(presentation) = presentations.get_mut(&placement.id) {
                presentation.campaign = Some(shell.campaign_named(track.role, &recording));
            }
        }
        let content = Content {
            country_colours: shown.country_colours.cloned(),
            page: shell.app.pages().shown().clone(),
            placements: placements.to_vec(),
            effective_options,
            presentations,
            unavailable,
            waiting,
            recording: recording.clone(),
            role: Some(role),
            branch: branch.id,
            extent: branch.extent,
            revision: shell.revision,
            compared: compared.clone(),
        };
        if shell.dashboard.shown().is_some_and(|held| held.page != content.page) {
            let cx = widget_core::Ctx::new(&shell.tokens, &shell.styles, &*shell.text, shell.revision).with_art(&shell.art);
            shell.dashboard.hover(None, &cx);
        }
        if let Err(why) = shell.dashboard.show(content, rects, area, arrangement.height * ppp, &mut shell.renderer) {
            shell.post(About::Fact(DASHBOARD.into()), why, Dismissal::ByUser);
            return;
        }
        shell.dashboard.remember(&shown);
    }
    shell.dashboard.clip_previews(&clips, &mut shell.renderer);
    shell.sync_dashboard_analytics_updating(role);
    let clock = shell.dashboard.clock(sample, frame_rate(shell.app.settings().value(), shell.display_rate));
    let clock_hour = clock.position.floor() as i32;
    let clock_speed = if clock.playing { clock.speed } else { 0.0 };
    let reduced = shell.look.reduced;
    let interval = if clock.playing && clock.speed > 0.0 { (1.0 / clock.speed) as f32 } else { f32::INFINITY };
    let fades = if dt > 0.0 && !reduced { scene_controls::runtime::fades(&shell.tokens, interval) } else { scene_marks::Fades::NONE };
    let scrubbing = matches!(shell.app.playback(), app_state::playback::Playback::Scrubbing { .. });
    let scrolling = shell.chrome.scrolling() || shell.chrome.scrolled_this_frame();
    let discrete_settle = shell.first_frame_drawn && !clock.playing && !scrubbing && !scrolling;
    let discrete_deadline = discrete_settle.then(|| std::time::Instant::now() + std::time::Duration::from_millis(45));
    let max_passes = if !shell.first_frame_drawn {
        3
    } else if discrete_settle {
        2
    } else {
        1
    };
    for pass in 0..max_passes {
        let mut waits: Vec<u64> = Vec::new();
        if let Some(mut asks) = shell.dashboard.asks(&clock) {
            dashboard_base::stamps::first("first ask sent");
            let (branch_id, generation, wanted) = (branch.id, asks.generation, asks.wanted);
            if !reader.superseded()
                && let Some((warm_reader, warm_branch, warm_list)) = shell.prewarmed.get_mut(&role)
                && warm_reader.ptr_eq(&Arc::downgrade(&reader))
                && *warm_branch == branch_id
            {
                let mut hit = Vec::new();
                let mut miss = Vec::new();
                for (instance, request) in asks.asks {
                    if let Some(pos) = warm_list.iter().position(|(inst, h, win, _)| *inst == instance && *h == request.hour && *win == request.window) {
                        let (_, _, _, found) = warm_list.swap_remove(pos);
                        hit.push(Delivery { request, found });
                    } else {
                        miss.push((instance, request));
                    }
                }
                if !hit.is_empty() {
                    dashboard_base::stamps::first("first answers applied");
                    shell.dashboard.arrived(generation, hit);
                    shell.dashboard.offer();
                }
                asks.asks = miss;
            }
            if !asks.asks.is_empty() {
                waits.extend(shell.ask_live(&reader, branch_id, generation, &wanted, asks.asks, clock_hour, clock_speed));
            }
        } else if pass == 0 {
            for lane in [&shell.live_tables, &shell.live_walked, &shell.live_windows] {
                let mut state = lane.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.follow(clock_hour, clock_speed);
            }
        }
        waits.extend(shell.compared_asks(&clock));
        let cold_turn = shell.dashboard.take_cold_turn();
        if !waits.is_empty() && (shell.first_frame_drawn || shell.held_pool.is_none() || shell.answer_wait.is_some()) {
            let budget = if !shell.first_frame_drawn && shell.held_pool.is_none() {
                shell.answer_wait.unwrap_or(std::time::Duration::from_secs(5))
            } else {
                shell.answer_wait.unwrap_or_else(|| {
                    if clock.playing {
                        std::time::Duration::from_micros(1500)
                    } else if let Some(deadline) = discrete_deadline {
                        let rem = deadline.saturating_duration_since(std::time::Instant::now());
                        if pass > 0 { rem.max(std::time::Duration::from_millis(6)) } else { rem }
                    } else if cold_turn {
                        std::time::Duration::from_millis(12)
                    } else {
                        std::time::Duration::from_secs_f64(0.5 / frame_rate(shell.app.settings().value(), shell.display_rate))
                    }
                })
            };
            if !budget.is_zero() {
                shell.answered_in_frame(&waits, budget);
            }
        }
        {
            let queue = shell.gpu.queue().clone();
            shell.art.register(&mut shell.renderer, &queue);
        }
        let collected = shell.collected();
        let cx = widget_core::Ctx::new(&shell.tokens, &shell.styles, &*shell.text, shell.revision).with_art(&shell.art).withholding(shell.withheld_details()).collecting(&collected);
        let pool = dashboard_engine::Pool { text: &*shell.text, art: &shell.art };
        if pass == 0 {
            shell.passes.end(Pass::Dashboard);
        }
        let budget = if !shell.first_frame_drawn || discrete_settle {
            u64::MAX
        } else {
            crate::dashboard::update_budget(frame_rate(shell.app.settings().value(), shell.display_rate), shell.passes.frame_ns())
        };
        let turn = if reduced { (0.0, 0.0) } else { (shell.measures.page_turn, shell.measures.page_turn_hold) };
        let passed = if pass == 0 { dt as f32 } else { 0.0 };
        let updated = shell.dashboard.update(&cx, pool, &clock, passed, fades, turn, reduced, budget, &mut shell.renderer);
        if let Err(why) = updated {
            shell.post(About::Fact(DASHBOARD.into()), why, Dismissal::ByUser);
            break;
        }
        if shell.first_frame_drawn {
            let more_time = discrete_deadline.is_some_and(|d| std::time::Instant::now() < d);
            if !shell.first_pictures_pending() {
                break;
            }
            if !more_time && !(pass == 0 && discrete_settle) {
                break;
            }
        } else if shell.held_pool.is_some() || !shell.first_pictures_pending() {
            break;
        }
    }
    shell.passes.end(Pass::Update);
    if shell.dashboard.visible() > 0 && !shell.first_pictures_pending() {
        dashboard_base::stamps::first("every visible widget at the hour");
    }
    prewarm(shell, &role, &recording, &branch, &reader, &clock);
    for (placement, kind) in shell.dashboard.moves() {
        let Some(view) = shell.app.pages().placement(placement).filter(|placed| placed.view.kind != kind).map(|placed| app_state::layout::ViewRef { kind, view: placed.view.view.clone() }) else { continue };
        shell.act(AppEvent::Frames(app_state::frame::FramesEvent::Set(placement, app_state::layout::Change::View(view))));
    }
}

pub(super) fn prewarm(
    shell: &mut Shell,
    role: &Role,
    recording: &RecordingId,
    branch: &app_state::session::Branch,
    reader: &Arc<Reader>,
    clock: &dashboard_engine::Clock,
) {
    let hour = clock.position.floor() as i32;
    let key = (recording.clone(), branch.id, hour);
    if shell.tab_prewarm.key.as_ref() != Some(&key) {
        shell.tab_prewarm.reset(Some(key.clone()));
    }
    let idle_ok = !shell.keep_shared_caches
        && shell.first_frame_drawn
        && shell.app.location() == Location::Analytics
        && matches!(shell.app.export().state(), app_state::export::Exporting::Idle)
        && !matches!(shell.app.frames(), app_state::frame::Frames::Open { .. })
        && !clock.playing
        && !shell.dashboard.turning()
        && !shell.first_pictures_pending()
        && !shell.map.loading()
        && shell.opening.is_empty()
        && shell.analytics_refreshes.is_empty()
        && shell.held_pool.is_none()
        && (shell.tab_prewarm.in_flight.is_some() || shell.pool.in_flight() == 0)
        && shell.live_tables.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0
        && shell.live_windows.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0
        && shell.live_walked.state.lock().unwrap_or_else(PoisonError::into_inner).active == 0;
    if !idle_ok {
        shell.tab_prewarm.cancel();
        shell.tab_prewarm.settled_since = None;
        return;
    }
    if shell.tab_prewarm.in_flight.is_some() {
        return;
    }
    let now = std::time::Instant::now();
    let settled_since = *shell.tab_prewarm.settled_since.get_or_insert(now);
    let delay = std::time::Duration::from_millis(450);
    if let Some(left) = delay.checked_sub(now.saturating_duration_since(settled_since)) {
        shell.due_for("tab prewarm", left.as_secs_f64().max(0.05));
        return;
    }
    let current = shell.app.pages().shown().clone();
    shell.tab_prewarm.warmed.insert(current.clone());
    let candidates: Vec<app_state::layout::PageId> = shell
        .app
        .pages()
        .document()
        .pages
        .iter()
        .filter(|p| p.id != current && !shell.dashboard.has_parked(&p.id) && !shell.tab_prewarm.warmed.contains(&p.id))
        .map(|p| p.id.clone())
        .collect();
    if candidates.is_empty() {
        return;
    }
    let Some(extent) = timeline::Span::new(branch.extent.first, branch.extent.last) else { return };
    let ppp = shell.pixels_per_point.max(0.5);
    let logical_w = shell.central.width().max(320.0);
    let logical_h = shell.central.height().max(240.0);
    let grid = shell.grid;
    let catalogue = shell.app.pages().catalogue().clone();
    let grid_w = crate::arrange::grid_width(logical_w, grid) as u32;
    let inset = crate::arrange::inset(grid);
    let area = scene_marks::Rect::new(0.0, 0.0, logical_w * ppp, (logical_h + 240.0) * ppp);
    let (gx, gy) = (inset * ppp, 0.0);
    for page_id in candidates {
        let Some(placements) = shell.app.pages().placements_of(&page_id).map(|p| p.to_vec()) else {
            shell.tab_prewarm.warmed.insert(page_id);
            continue;
        };
        let arrangement = app_state::layout::arranged(&placements, grid_w, grid, |pl| catalogue.least_rows(&pl.view));
        let rects: BTreeMap<app_state::layout::PlacementId, scene_marks::Rect> = arrangement
            .widgets
            .iter()
            .map(|arranged| {
                let r = arranged.rect;
                (arranged.id, scene_marks::Rect::new((gx + r.x * ppp).round(), (gy + r.y * ppp).round(), (gx + (r.x + r.w) * ppp).round(), (gy + (r.y + r.h) * ppp).round()))
            })
            .collect();
        let grouped = placements.iter().any(|p| crate::groups::wants(&catalogue, p));
        let Some(source) = shell.dashboard_source(*role, hour, grouped) else { return };
        let (effective_options, _, unavailable, waiting) = crate::export::presented(&catalogue, &placements, |_| Some(&source), false);
        let mut engine_placements = Vec::new();
        let mut times = Vec::new();
        for placement in &placements {
            let placement_role = match placement.reads {
                app_state::layout::Reads::Shown => *role,
                app_state::layout::Reads::Role(other) => other,
            };
            if placement_role != *role || crate::catalogue::is_map(&placement.view) || unavailable.contains_key(&placement.id) || waiting.contains(&placement.id) {
                continue;
            }
            let Some(&rect) = rects.get(&placement.id) else { continue };
            if !rect.intersects(&area) {
                continue;
            }
            let effective = effective_options.get(&placement.id).unwrap_or(&placement.options);
            let Some(view) = crate::catalogue::find(&placement.view) else { continue };
            let Ok(options) = crate::catalogue::options(view, &crate::catalogue::while_following(effective, placement.time, branch.extent.last)) else { continue };
            let bind = match placement.time {
                app_state::layout::TimeMode::Follow => dashboard_engine::TimeBind::Follow,
                app_state::layout::TimeMode::Campaign => dashboard_engine::TimeBind::Campaign,
                app_state::layout::TimeMode::Pin(h) => dashboard_engine::TimeBind::Pin(h),
                app_state::layout::TimeMode::Range { from, to } => dashboard_engine::TimeBind::Range { from, to },
            };
            engine_placements.push(dashboard_engine::Placement { key: u64::from(placement.id.0), view, options, rect });
            times.push(bind);
        }
        if engine_placements.is_empty() {
            shell.tab_prewarm.warmed.insert(page_id);
            continue;
        }
        let Ok(mut page) = dashboard_engine::Page::new(engine_placements, extent) else {
            shell.tab_prewarm.warmed.insert(page_id);
            continue;
        };
        for (at, time) in times.into_iter().enumerate() {
            page.set_time(at, time);
        }
        let prewarm_clock = dashboard_engine::Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation: 1 };
        let frame = page.frame(&prewarm_clock);
        if frame.requests.is_empty() {
            shell.tab_prewarm.warmed.insert(page_id);
            continue;
        }
        let asks: Vec<(Instance, dashboard_engine::Request)> = frame.requests.into_iter().map(|req| (page.engine().instance(req.source).clone(), req)).collect();
        let wanted = dashboard_engine::Wanted::with_generation(asks.iter().map(|(_, req)| req.serial), prewarm_clock.generation);
        drop(page);
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        shell.tab_prewarm.next_id = shell.tab_prewarm.next_id.wrapping_add(1);
        let job_id = shell.tab_prewarm.next_id;
        shell.tab_prewarm.in_flight = Some((job_id, page_id.clone(), Arc::clone(&cancel), wanted.clone()));
        let reader = Arc::clone(reader);
        let branch_id = branch.id;
        let done_key = key.clone();
        let fail_key = key;
        let done_page = page_id.clone();
        let fail_page = page_id;
        shell.pool.run(
            move || {
                let mut completed = false;
                if !cancel.load(std::sync::atomic::Ordering::Relaxed)
                    && let Ok(live) = reader.live(branch_id)
                {
                    let (walked, fast): (Vec<_>, Vec<_>) = asks.into_iter().partition(|(inst, _)| recorder_forms::decl::written_of(inst.name()).is_some_and(|d| d.walked));
                    if !fast.is_empty() && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        let _ = live.deliver_ahead(&fast, &wanted);
                    }
                    if !walked.is_empty() && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        let _ = live.deliver_ahead(&walked, &wanted);
                    }
                    completed = !cancel.load(std::sync::atomic::Ordering::Relaxed);
                }
                Done::TabWarmed { id: job_id, key: done_key, page: done_page, completed }
            },
            move |_| Done::TabWarmed { id: job_id, key: fail_key, page: fail_page, completed: false },
        );
        return;
    }
}
