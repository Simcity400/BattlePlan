use super::*;

pub(super) fn prepare(
    folders: Folders,
    overrides: &Overrides,
    size: [u32; 2],
    pixels_per_point: f32,
    wake: Arc<dyn Fn() + Send + Sync>,
    shared_text: Option<Arc<TextSystem>>,
) -> Result<PreparedShell, String> {
    dashboard_base::stamps::span("startup: rayon pool", viewer_runtime::parallel::name_shared_pool);
    let settings_began = dashboard_base::stamps::began();
    let documents = &folders.documents;
    let update_data = platform::data_dir().unwrap_or_else(|_| folders.data.clone());
    let channel = crate::update_host::initial_channel(&update_data, app_update::Build::current());
    let updates = crate::update_host::UpdateHost::headless(update_data, Arc::clone(&wake));
    let session_folders = app_state::settings::Folders { game: overrides.game.clone(), user: overrides.user.clone(), recordings: overrides.library.clone() };
    let shared_read = folders.shared.read();
    let mut settings_restored: Restored<app_state::settings::Settings> = restored(&documents.settings);
    let (mut shared_known, shared_notice) = match &shared_read {
        Ok(read) => {
            for warning in &read.warnings {
                eprintln!("battleplan: {warning}");
            }
            (SharedKnown::of(&folders.shared, read), None)
        }
        Err(error) => (SharedKnown::unread(&folders.shared), Some(format!("Folders Unreadable: BattlePlan uses the default folders until the shared folder settings can be read. {error}"))),
    };
    let shared_folders = shared_known.folders();
    match &mut settings_restored {
        Restored::Read(saved) => {
            saved.folders.user.clone_from(&shared_folders.user);
            saved.folders.recordings.clone_from(&shared_folders.recordings);
        }
        Restored::Missing => {
            let mut fresh = app_state::settings::Settings { review_folders: overrides.interactive, ..Default::default() };
            fresh.folders.user.clone_from(&shared_folders.user);
            fresh.folders.recordings.clone_from(&shared_folders.recordings);
            settings_restored = Restored::Read(fresh);
        }
        Restored::Unreadable(_) => {}
    }
    if !folders.explicit_data && let Restored::Read(saved) = &mut settings_restored {
        let chosen = &mut saved.folders;
        if session_folders.game.is_none() && chosen.game.as_deref().is_some_and(|game| !platform::network::over_network(game) && !crate::detect::game_installed(game)) {
            chosen.game = None;
        }
        let need_game = chosen.game.is_none() && session_folders.game.is_none();
        let need_user = chosen.user.is_none() && session_folders.user.is_none();
        if need_game || need_user {
            let mut found = dashboard_base::stamps::span("startup: detect folders", || safe_detected(crate::detect::detect_folders(documents.settings.parent()), &folders.roots, &session_folders));
            found.game = found.game.filter(|_| need_game);
            found.user = found.user.filter(|_| need_user);
            apply_detected(chosen, found, &mut shared_known);
        }
    }
    let saved_folders = match &settings_restored {
        Restored::Read(saved) => saved.folders.without(&overrides.set_aside),
        Restored::Missing | Restored::Unreadable(_) => app_state::settings::Folders::default(),
    };
    let effective_folders = session_folders.over(&saved_folders);
    let held = match overrides.dev_session.as_deref().map(crate::dev_session::read).transpose() {
        Ok(held) => held.flatten(),
        Err(why) => {
            eprintln!("battleplan: {}: starting afresh: {why}", crate::dev_session::NOTICE);
            None
        }
    };
    let resumed = held.filter(|_| overrides.launch.is_none()).and_then(|held| Some((held.launch()?, held)));
    let content_ready = effective_folders.game.is_some() && effective_folders.user.is_some();
    let start = Start {
        catalogue: dashboard_base::stamps::span("startup: catalogue", crate::catalogue::build),
        pages: restored(&documents.layouts),
        settings: settings_restored,
        session: session_folders,
        set_aside: overrides.set_aside.clone(),
        notes: restored(&documents.notes),
        updates_off: crate::update_host::initial_disabled(),
        content_ready,
        launch: overrides.launch.clone().or_else(|| resumed.as_ref().map(|(launch, _)| launch.clone())),
        paths: if cfg!(windows) { app_state::settings::PathSyntax::Windows } else { app_state::settings::PathSyntax::Unix },
        grid: unit_grid()?,
    };
    let grid = start.grid;
    let (app, effects) = App::new_with_channel(start, Some(channel));
    let (heard, answered) = std::sync::mpsc::channel();
    let wakes = Arc::clone(&wake);
    let answers = crate::folder_answers::FolderAnswers::new(folders.roots.clone(), move |folder, answer| {
        if heard.send((folder, answer)).is_ok() {
            wakes();
        }
    });
    let opened: Vec<PathBuf> = effects.iter().filter_map(|effect| match effect {
        AppEffect::Campaign(_, CampaignEffect::Open { path, .. }) => path.parent().map(std::path::Path::to_owned),
        _ => None,
    }).collect();
    let content = [&effective_folders.game, &effective_folders.user].into_iter().flatten().cloned().collect::<Vec<_>>();
    answers.ask(content.iter().cloned().chain(effective_folders.recordings.clone()).chain(opened), false);
    dashboard_base::stamps::ended("startup: settings & pages", settings_began);
    let settings = app.settings().value();
    let system_reduced = crate::style::system_reduced_motion();
    let ppp = pixels_per_point * zoom(&app);
    let look = crate::style::Look::of(settings, (true, system_reduced), ppp);
    let mut refused = None;
    let theme = crate::style::theme(settings, look.mode).unwrap_or_else(|why| {
        refused = Some(why);
        crate::style::built_in(settings, look.mode)
    });
    let styled = crate::style::styled(&theme, ppp)?.typed(look.typography);
    let text = shared_text.unwrap_or_else(|| Arc::new(dashboard_base::stamps::span("fonts: text system", text_system)));
    if look.families.iter().any(Option::is_some) {
        text.choose(look.families.clone());
        if !scene_text::Catalogue::bundles(&look.families) {
            dashboard_base::stamps::span("fonts: installed", scene_text::Catalogue::system);
        }
    }
    let _ = dashboard_base::stamps::span("fonts: tabular primary", scene_text::tabular_primary_font);
    let wake_pool = Arc::clone(&wake);
    let threads = viewer_runtime::parallel::usable_processors().saturating_sub(1).clamp(1, 6);
    let measuring: Arc<dyn scene_marks::TextMeasure + Send + Sync> = text.clone();
    let (projector, mut pool, saves) = dashboard_base::stamps::span("startup: pools", || {
        let projector = dashboard_engine::projector(crate::dashboard::projection_threads(), Arc::clone(&wake)).map_err(|error| error.to_string())?;
        let saves = Pool::new(SAVES_AT_ONCE, Arc::clone(&wake_pool)).map_err(|error| error.to_string())?;
        let pool = Pool::new(threads, wake_pool).map_err(|error| error.to_string())?;
        Ok::<_, String>((projector, pool, saves))
    })?;
    let mut opening = BTreeMap::new();
    let mut lists = 0u64;
    let mut startup_listing = false;
    let mut remaining_effects = Vec::with_capacity(effects.len());
    let resumed_location = resumed.as_ref().and_then(|(_, held)| held.location);
    let initial_analytics = resumed_location.unwrap_or_else(|| app.location()) == Location::Analytics;
    let launch_target = overrides.launch.as_ref().or_else(|| resumed.as_ref().map(|(launch, _)| launch));
    crate::native::show_hidden(app.settings().value().show_hidden);
    recording_facts::set_cache_dir(folders.content_cache.clone());
    recorder_forms::local_cache::set_cache_root(folders.content_cache.join("form-cache"));
    content_reader_layers::set_hash_cache_dir(folders.content_cache.clone());
    let held = in_reach(effective_folders.clone(), &answers);
    let prepared = (held.game.unwrap_or_default(), held.user.unwrap_or_default());
    content_reader_layers::set_install_dirs(prepared.0.clone(), prepared.1.clone());
    for effect in effects {
        match effect {
            AppEffect::Library(LibraryEffect::List { token, folder }) => {
                lists += 1;
                startup_listing = true;
                let cache_dir = folders.data.clone();
                let made_when_needed = replay_settings::recorder_settings::same_path(&folder, &folders.shared.default_recordings);
                run_where(
                    &mut pool,
                    answers.holds_up(&folder),
                    move || Done::Listed { token, born: crate::watch::born(&folder), result: io::list_cached(&folder, made_when_needed, &cache_dir) },
                    move |why| Done::Listed { token, born: None, result: Err(why) },
                );
            }
            AppEffect::Campaign(role, CampaignEffect::Open { token, path, joins, revision }) => {
                let (entry, control) = make_opening(token, &wake);
                let (prepared, opened_with) = (prepared.clone(), Arc::clone(&entry.content));
                if let Some(previous) = opening.insert(role, entry) {
                    previous.cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                let shown_role = app.campaigns().shown_role().unwrap_or(Role(0));
                let placements = app.pages().placements();
                let role_used = role == shown_role || placements.iter().any(|p| app.role_for(p.reads) == role);
                let art_guard = (role == shown_role).then(|| {
                    io::Guard(
                        crate::publish::Protection::of(vec![path.clone()], &app.in_use(), app.session())
                            .asking(app.asked_folders(), app.session(), &folders.roots)
                            .keeping_own(&folders.roots),
                    )
                });
                let (wanted, content_answers, cache) = (effective_folders.clone(), answers.clone(), folders.content_cache.clone());
                let prewarm = (initial_analytics && role_used).then(|| {
                    let placements = placements.to_vec();
                    let catalogue = app.pages().catalogue().clone();
                    let want_groups = placements.iter().any(|p| app.role_for(p.reads) == role && crate::groups::wants(&catalogue, p));
                    let sidebar = &app.settings().value().sidebar;
                    let sidebar_width = if sidebar.shown { f32::from(sidebar.width) } else { 0.0 };
                    StartupPrewarm {
                        placements,
                        catalogue,
                        shown_role,
                        followed: crate::export::Follow::at(&app, role),
                        joins: joins.clone(),
                        notes: app.notes().value().clone(),
                        launch_branch: (role == shown_role).then(|| launch_target.and_then(|l| l.branch)).flatten(),
                        launch_hour: (role == shown_role).then(|| launch_target.and_then(|l| l.hour)).flatten(),
                        size,
                        ppp,
                        sidebar_width,
                        grid,
                        want_groups,
                    }
                });
                run_where(
                    &mut pool,
                    answers.holds_up(&path),
                    move || {
                        let cancelled = || control.cancel.as_ref().is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
                        if !cancelled() {
                            content_answers.settle(crate::folder_answers::OPENING_WAITS, |folder| [&wanted.game, &wanted.user].into_iter().flatten().any(|content| content == folder));
                        }
                        let cancelled = cancelled();
                        let held = in_reach(wanted, &content_answers);
                        if !cancelled {
                            content_reader_layers::replace_install_dirs(&prepared, (held.game.clone().unwrap_or_default(), held.user.clone().unwrap_or_default()));
                            let _ = opened_with.set(content_reader_layers::install_dirs());
                        }
                        let mut art_folders = art_guard.and_then(|guard| Some((held.game?, held.user?, cache, guard)));
                        let result = if cancelled {
                            Err("The recording open was cancelled.".to_owned())
                        } else {
                            io::open_watched_immediate(&path, &joins, || Ok(()))
                        }
                        .and_then(|opened| match revision {
                            Some(revision) if opened.0.revision != revision => Err(format!("{} {}", crate::revision::ANOTHER_REVISION, path.display())),
                            _ => Ok(opened),
                        });
                        let result = result.map(|(recording, reader)| {
                            let reader = Arc::new(reader);
                            let mut warmed = prewarm.and_then(|plan| prewarm_analytics(&reader, &recording, role, plan, &mut art_folders));
                            let art_loader = warmed
                                .as_mut()
                                .and_then(|w| w.art_loader.take())
                                .or_else(|| art_folders.map(|f| load_prewarmed_art(&reader, f)));
                            Box::new((recording, reader, warmed, art_loader))
                        }).map_err(unopened(&path));
                        Done::Opened { role, token, result }
                    },
                    move |why| Done::Opened { role, token, result: Err(Unopened { why, gone: false }) },
                );
            }
            other => remaining_effects.push(other),
        }
    }
    let recorder_settings = folders.recorder_settings.clone();
    pool.run(move || Done::Flags(crate::library_controls::flags(&recorder_settings)), |why| Done::Flags(Err(why)));
    let pipeline_cache_bytes = std::fs::read(pipeline_cache_dir(&folders.data).join(crate::gpu_startup::PIPELINE_CACHE_FILE)).ok();
    let dev = match (&overrides.dev_styles, &overrides.dev_theme) {
        (None, None) => None,
        (design, theme) => Some(crate::dev_styles::DevStyles::start(design.clone(), theme.clone(), Arc::clone(&wake))?),
    };
    let dev_session = overrides.dev_session.clone().map(|path| crate::dev_session::DevSession::new(path, resumed.as_ref().map(|(_, held)| crate::dev_session::Restoring::new(held.clone()))));
    let dashboard = Dashboard::detached(projector, measuring);
    Ok(PreparedShell {
        app,
        remaining_effects,
        folders,
        updates,
        shared_known,
        shared_notice,
        resumed_location,
        dev,
        dev_session,
        grid,
        unavailable: crate::catalogue::unavailable(),
        system_reduced,
        window_ppp: pixels_per_point,
        ppp,
        look,
        styled,
        refused,
        text,
        dashboard,
        pool,
        saves,
        opening,
        lists,
        startup_listing,
        wake,
        pipeline_cache_bytes,
        answers,
        answered,
    })
}

pub(super) fn assemble(
    prepared: PreparedShell,
    gpu: Gpu,
    prepared_gpu: Option<crate::gpu_startup::PreparedGpu>,
    size: [u32; 2],
    pixels_per_point: f32,
) -> Result<Shell, String> {
    let PreparedShell {
        app,
        remaining_effects,
        folders,
        updates,
        shared_known,
        shared_notice,
        resumed_location,
        dev,
        dev_session,
        grid,
        unavailable,
        system_reduced,
        window_ppp,
        mut ppp,
        mut look,
        mut styled,
        mut refused,
        text,
        dashboard,
        pool,
        saves,
        opening,
        lists,
        startup_listing,
        wake,
        pipeline_cache_bytes,
        answers,
        answered,
    } = prepared;
    if (pixels_per_point - window_ppp).abs() > f32::EPSILON {
        let settings = app.settings().value();
        ppp = pixels_per_point * zoom(&app);
        look = crate::style::Look::of(settings, (true, system_reduced), ppp);
        refused = None;
        let theme = crate::style::theme(settings, look.mode).unwrap_or_else(|why| {
            refused = Some(why);
            crate::style::built_in(settings, look.mode)
        });
        styled = crate::style::styled(&theme, ppp)?.typed(look.typography);
    }
    let reduced = look.reduced;
    let map_wake = Arc::clone(&wake);
    let mut map = crate::map::MapView::new(Arc::new(move |delay: Duration| {
        if delay.is_zero() {
            map_wake();
        }
    }));
    map.restyle(&styled.logical, &styled.logical_styles, reduced);
    let mut chrome = dashboard_base::stamps::span("startup: chrome", || crate::chrome::new_chrome(gpu.device(), gpu.format, &styled.logical, &styled.logical_styles, reduced));
    let (tokens, styles, mode) = (styled.tokens, styled.styles, look.mode);
    if look.families.iter().any(Option::is_some) {
        dashboard_base::stamps::span("fonts: refont", || {
            chrome.refont(&look.families);
        });
    }
    let adapter_info = gpu.map.adapter.get_info();
    let shader_digest = crate::gpu_startup::shader_digest(&scene_render::SHADER_SOURCES);
    let pipeline_key = crate::gpu_startup::pipeline_cache_key(&adapter_info, gpu.format, shader_digest);
    let cached_pipeline_data = pipeline_cache_bytes.as_deref().and_then(|bytes| crate::gpu_startup::decode_pipeline_cache(bytes, &pipeline_key));
    let pipeline_cache_hit = cached_pipeline_data.is_some();
    let pipeline_cache = if gpu.device().features().contains(wgpu::Features::PIPELINE_CACHE) {
        // SAFETY: wgpu validates or ignores driver cache data via fallback: true, and decode_pipeline_cache verified the adapter, format, and shader digest match.
        Some(unsafe {
            gpu.device().create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("battleplan scene pipeline cache"),
                data: cached_pipeline_data,
                fallback: true,
            })
        })
    } else {
        None
    };
    let renderer = dashboard_base::stamps::span("shaders: scene renderer", || {
        Renderer::new_with_cache(gpu.device(), gpu.format, RendererOptions::default(), Arc::clone(&text), pipeline_cache.as_ref())
    })
    .map_err(|error| unstarted(&error))?;
    let pipeline_to_save = if !pipeline_cache_hit {
        pipeline_cache.as_ref().and_then(wgpu::PipelineCache::get_data).filter(|data| !data.is_empty())
    } else {
        None
    };
    let gpu_to_record = prepared_gpu.filter(|prep| crate::gpu_startup::needs_record(prep, &adapter_info));
    if pipeline_to_save.is_some() || gpu_to_record.is_some() {
        let cache_dir = pipeline_cache_dir(&folders.data);
        let format = gpu.format;
        let info = adapter_info;
        let _ = std::thread::Builder::new()
            .name("battleplan cache".into())
            .spawn(move || {
                viewer_runtime::worker_priority::background_priority();
                if let Some(prep) = gpu_to_record {
                    crate::gpu_startup::record_after_open(&prep, &info);
                }
                if let Some(data) = pipeline_to_save {
                    crate::gpu_startup::save_pipeline_cache(&cache_dir, &info, format, shader_digest, &data);
                }
            });
    }
    shader_pipeline::artwork::share_device(gpu.device().clone(), gpu.queue().clone());
    recording::set_spare_cap(1 << 20);
    chrome.measure_with(Arc::clone(&text) as Arc<dyn scene_marks::TextMeasure + Send + Sync>);
    let gpu_timer = crate::headless::draw::GpuFrameTimer::new(gpu.device(), gpu.queue());
    let mut shell = Shell {
        app,
        gpu_timer,
        text,
        revision: app_capture::ctx_revision(mode, ppp),
        look,
        grid,
        unavailable,
        window_ppp: pixels_per_point,
        measures: scene_controls::runtime::Measures::of(&tokens, &styles),
        tokens,
        styles,
        renderer,
        chrome,
        seen: crate::seen::Seen::default(),
        map,
        dashboard,
        pool,
        saves,
        held: Vec::new(),
        readers: BTreeMap::new(),
        folders,
        counts: Counts::default(),
        routing: Routing::default(),
        central: egui::Rect::NOTHING,
        pixels_per_point: ppp,
        size,
        visible: true,
        typing: None,
        last_lost: None,
        passes: crate::passes::Passes::default(),
        meter: BTreeMap::new(),
        time: 0.0,
        deadline: f64::INFINITY,
        redraw: true,
        resting: 0.0,
        window: None,
        because: Vec::new(),
        system_dark: true,
        system_reduced,
        system_glass: crate::style::system_transparency(),
        display_rate: None,
        watcher: None,
        shared_known,
        dev,
        dev_theme: None,
        dev_theme_rev: 0,
        restyle_key: None,
        arrangement_version: 0,
        arrangement_cache: None,
        rects_cache: None,
        presets_loaded: None,
        presets_asked: None,
        caches_releasing: std::collections::HashSet::new(),
        feed_counts_asked: None,
        startup_listing,
        prewarmed: BTreeMap::new(),
        prewarmed_art: None,
        protected_key: None,
        readers_rev: 0,
        menu_empty: true,
        dev_session,
        watching: None,
        refreshes: 0,
        watched: 0,
        lists,
        wake,
        lane: crate::lane::Lane::default(),
        published: Arc::default(),
        map_made_with: None,
        answers,
        answered,
        opening,
        analytics_refreshes: BTreeMap::new(),
        cancelled_refreshes: Vec::new(),
        exporting: None,
        export_held: None,
        export_source: None,
        export_shot: None,
        export_texture: None,
        export_preview_worker: None,
        export_preview_gen: 0,
        export_preview_render_ms: None,
        paused_analytics: false,
        content_changed: std::collections::BTreeSet::new(),
        backdrop_pixels: Vec::new(),
        main_rect: None,
        map_still: None,
        battle_art: Vec::new(),
        picking: false,
        export_encoder: None,
        export_jobs: 0,
        previews: crate::export::Previews::default(),
        export_counts: None,
        export_summary: None,
        export_bands: Vec::new(),
        export_thumbs: Vec::new(),
        export_thumb_busy: false,
        export_thumb_ids: Vec::new(),
        export_units: None,
        export_need: None,
        encoders: None,
        dispatched: Vec::new(),
        held_pool: None,
        held_saves: None,
        finish_budget: std::time::Duration::from_secs(FINISH_SECONDS),
        answer_wait: None,
        first_frame_drawn: false,
        asked_live: 0,
        live_tables: Arc::default(),
        live_walked: Arc::default(),
        live_windows: Arc::default(),
        tab_prewarm: TabPrewarm::default(),
        art_held: None,
        art_told: None,
        unconfirmed: BTreeMap::new(),
        drawn_zoom: 1.0,
        timed_since: BTreeMap::new(),
        intents: Vec::new(),
        art: crate::art::Art::default(),
        cache: None,
        diagnostics_shown: false,
        diagnostics_visit: 0,
        keybinds: None,
        keybinds_asked: None,
        campaign_releases: Arc::default(),
        game_buttons: crate::input::CampaignRead::default(),
        campaign_keybinds: crate::input::CampaignRead::default(),
        keys_cached: None,
        game_settings: crate::map_settings::GameSettings::default(),
        game_asked: None,
        visual_mods: crate::map_mods::Mods::default(),
        mods_asked: 0,
        map_framed: f64::NEG_INFINITY,
        map_frames_due: 0,
        clock_held: false,
        copied: None,
        countries: BTreeMap::new(),
        countries_failed: BTreeMap::new(),
        countries_asked: BTreeMap::new(),
        picker_countries: None,
        groups: BTreeMap::new(),
        groups_asked: std::collections::BTreeSet::new(),
        choice_rows: BTreeMap::new(),
        export_rows: BTreeMap::new(),
        export_facts: Vec::new(),
        replace_on_open: None,
        scratch: None,
        watch_failed: None,
        countries_requests: 0,
        header_reads: Vec::new(),
        header_measures: Vec::new(),
        chrome_art: BTreeMap::new(),
        header_shield: crate::shield_flag::HeaderShield::default(),
        releases: Vec::new(),
        presses: Vec::new(),
        paged: Vec::new(),
        due_why: "",
        held_frames: Vec::new(),
        trace: false,
        detail_modal: None,
        icon_menu: None,
        installed: Installed::Unasked,
        announcement: None,
        lift: None,
        dragged: None,
        glides: BTreeMap::new(),
        raised: None,
        reserved: None,
        plate: None,
        room: None,
        updates,
        cursor_grab: None,
        map_cursor: egui::CursorIcon::Default,
        details: crate::details::Host::default(),
        texts: crate::details::game_text::Texts::default(),
        aircraft: crate::details::aircraft::AircraftPicker::default(),
        battles: crate::details::battle::Battles::default(),
        naval_hover: app_state::details::Reads::default(),
        naval_hover_key: None,
        lent: None,
        popout_asks: Vec::new(),
        window_asks: Vec::new(),
        renderer_size: [0, 0],
        maximised: false,
        full_screen: None,
        agent: None,
        agent_stop: false,
        agent_file: None,
        agent_refresh: BTreeMap::new(),
        overlaying: None,
        popout_central: egui::Rect::ZERO,
        popout_menu_scene: None,
        popout_window_asks: Vec::new(),
        overlay_pixels: None,
        frame_scenes: Vec::new(),
        menu_scene: None,
        usage: Usage::default(),
        frame_wants: Vec::new(),
        brand_art: None,
        popout_drawn: 0,
        popout_chrome: None,
        battle_pressed: None,
        games: crate::details::game::Games::default(),
        leaders: crate::details::leaders::Leaders::default(),
        reader_windows: crate::details::reader::Readers::default(),
        leader_pressed: None,
        gpu_recycle: GpuRecycle::default(),
        last_trim: std::time::Instant::now(),
        keep_shared_caches: false,
        exit: false,
        gpu,
    };
    shell.dress();
    if let Some(why) = refused {
        shell.post(About::Fact(THEME.into()), why, Dismissal::ByUser);
    }
    let mut queue = VecDeque::new();
    for effect in remaining_effects {
        effects::execute(&mut shell, effect, &mut queue);
    }
    shell.drain(queue);
    if let Some(location) = resumed_location {
        shell.act(AppEvent::Go(location));
    }
    if let Some(text) = shared_notice {
        shell.post(About::Fact(SHARED_FOLDERS.into()), text, Dismissal::ByUser);
    }
    for name in shell.look.theme.images().map(str::to_owned).collect::<Vec<_>>() {
        shell.check_backdrop(name);
    }
    Ok(shell)
}
