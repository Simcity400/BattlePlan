use super::*;

pub(super) fn execute(shell: &mut Shell, effect: AppEffect, queue: &mut VecDeque<AppEvent>) {
    match effect {
        AppEffect::Campaign(role, CampaignEffect::Open { token, path, joins, revision }) => {
            let replace = match shell.replace_on_open.take() {
                Some(from) => match shell.confine(&path, true) {
                    Ok(()) => Ok(Some(from)),
                    Err(why) => Err(why),
                },
                None => Ok(None),
            };
            let art_folders = (!shell.first_frame_drawn
                && shell.art.loader().is_none()
                && shell.prewarmed_art.is_none()
                && shell.app.campaigns().shown_role().unwrap_or(Role(0)) == role)
                .then(|| {
                    let folders = shell.app.folders();
                    Some((folders.game?, folders.user?, shell.folders.content_cache.clone(), shell.guard()))
                })
                .flatten();
            let control = shell.begin_opening(role, token);
            shell.pool.run(move || {
                let cancelled = control.cancel.as_ref().is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
                let result = if cancelled {
                    Err("The recording open was cancelled.".to_owned())
                } else {
                    replace.and_then(|replace| io::open_watched_immediate(&path, &joins, || match replace {
                        Some(from) => std::fs::copy(&from, &path).map(drop).map_err(|error| format!("Couldn’t replace {} for the script: {error}", path.display())),
                        None => Ok(()),
                    }))
                }
                .and_then(|opened| match revision {
                    Some(revision) if opened.0.revision != revision => Err(format!("{} {}", crate::revision::ANOTHER_REVISION, path.display())),
                    _ => Ok(opened),
                });
                Done::Opened {
                    role,
                    token,
                    result: result
                        .map(|(recording, reader)| {
                            let reader = Arc::new(reader);
                            let art_loader = art_folders.map(|f| load_prewarmed_art(&reader, f));
                            Box::new((recording, reader, None, art_loader))
                        })
                        .map_err(unopened(&path)),
                }
            }, move |why| Done::Opened { role, token, result: Err(Unopened { why, gone: false }) });
        }
        AppEffect::Campaign(role, CampaignEffect::Follow { token, path, joins }) => {
            let control = shell.begin_opening(role, token);
            shell.pool.run(
                move || {
                    let cancelled = control.cancel.as_ref().is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
                    let result = if cancelled {
                        Err("The recording open was cancelled.".to_owned())
                    } else {
                        io::reopen_immediate(&path, &joins)
                    };
                    Done::Opened { role, token, result: result.map(|(recording, reader)| Box::new((recording, Arc::new(reader), None, None))).map_err(unopened(&path)) }
                },
                move |why| Done::Opened { role, token, result: Err(Unopened { why, gone: false }) },
            );
        }
        AppEffect::Campaign(role, CampaignEffect::Release { recording }) => {
            if let Some(entry) = shell.opening.remove(&role) {
                entry.cancel.store(true, std::sync::atomic::Ordering::Release);
            }
            shell.cancel_analytics_refresh(role);
            shell.prewarmed.remove(&role);
            shell.dashboard.diagnostics.remove(&role);
            if let Some(reader) = shell.readers.remove(&role) {
                let path = reader.path();
                if shell.app.campaigns().holding(&path).is_none() {
                    shell.agent_refresh.remove(&path);
                }
                shell.readers_rev = shell.readers_rev.wrapping_add(1);
                shell.counts.readers_released += 1;
            }
            if shell.dashboard.shown().is_some_and(|key| key.role == Some(role) && key.recording == recording) {
                shell.dashboard.clear(&mut shell.renderer);
            }
            content_reader_layers::release_playback_caches();
            shader_pipeline::artwork::release_caches();
            recording::broadcast_workers(engine_heap::return_freed);
            dashboard_engine::broadcast_workers(engine_heap::return_freed);
            engine_heap::purge_all();
        }
        AppEffect::Campaign(role, CampaignEffect::Check { token, revision, paths }) => {
            shell.pool.run(move || {
                let event = match crate::revision::first(&paths, &revision, crate::revision::at) {
                    Ok(to) => CampaignEvent::Repointed { token, to },
                    Err(why) => CampaignEvent::NotRepointed { token, why },
                };
                Done::App(Box::new(AppEvent::Campaign(role, event)))
            }, move |why| Done::App(Box::new(AppEvent::Campaign(role, CampaignEvent::NotRepointed { token, why }))));
        }
        AppEffect::Campaign(role, CampaignEffect::Repoint { path, .. }) => {
            if let Some(reader) = shell.readers.get(&role) {
                if let Some(guard) = shell.agent_refresh.remove(&reader.path()) {
                    shell.agent_refresh.insert(path.clone(), guard);
                }
                reader.repoint(path);
            }
        }
        AppEffect::Header(role, HeaderEffect::Resolve { token, slot, branch, hour }) => match shell.readers.get(&role).map(Arc::clone) {
            Some(reader) => {
                shell.pool.run(
                    move || Done::Header { role, event: app_state::country::HeaderEvent::Resolved { token, holder: reader.countries(branch).ok().and_then(|countries| countries.holder(slot, hour)) } },
                    move |why| panicked("header country", why, Done::Header { role, event: app_state::country::HeaderEvent::Resolved { token, holder: None } }),
                );
            }
            None => queue.push_back(AppEvent::Header(role, app_state::country::HeaderEvent::Resolved { token, holder: None })),
        },
        AppEffect::Header(_, HeaderEffect::Dropped { .. }) => {}
        AppEffect::PopOut(ask) => {
            if matches!(ask, app_state::map::PopOutEffect::Drop { .. }) {
                shell.popout_chrome = None;
                shell.popout_central = egui::Rect::ZERO;
                shell.popout_window_asks.clear();
                if let Some((id, _)) = shell.popout_menu_scene.take() {
                    let _ = shell.renderer.remove_widget(id);
                }
                if shell.full_screen == Some(FullScreen::PopOut) {
                    shell.set_full_screen(None);
                }
            }
            shell.popout_asks.push(ask);
            shell.redraw = true;
        }
        AppEffect::Map(surface, MapEffect::Create { token, generation, camera, showing, kept }) => {
            let folders = shell.map_folders();
            let holder = shell.readers.values().find(|reader| reader.holds(&showing.recording, &showing.revision, &showing.joins));
            let made = match holder.map(|reader| reader.map_source()).transpose() {
                Ok(source) => {
                    let settings = shell.map_settings();
                    let host = shell.map_host();
                    let created = shell.map.create((token, generation), (camera, &kept), &showing, source, &shell.gpu.map, shell.gpu.format, (&folders, &settings, host));
                    for teardown in shell.map.take_teardowns() {
                        shell.gpu_recycle.run_teardown(teardown);
                    }
                    if created.is_ok() {
                        shell.map.options(&shell.app.map_options());
                    }
                    created
                }
                Err(why) => Err(why),
            };
            queue.push_back(AppEvent::Map(surface, match made {
                Ok(()) => MapEvent::Created { token },
                Err(why) => MapEvent::NotCreated { token, why },
            }));
        }
        AppEffect::Map(_, MapEffect::Configure { token, generation, camera }) => shell.map.configure(token, generation, camera),
        AppEffect::Map(_, MapEffect::PointerGone) => {
            shell.map.input(egui::Event::PointerGone);
            shell.map_cursor = egui::CursorIcon::Default;
            shell.redraw = true;
        }
        AppEffect::Map(_, MapEffect::Park { token }) => {
            shell.map.park(token);
            for reader in shell.readers.values() {
                reader.native().release_caches(false);
            }
            engine_heap::purge_all();
        }
        AppEffect::Map(_, MapEffect::Destroy { token }) => {
            let Some(teardown) = shell.map.destroy_async(token) else { return };
            for reader in shell.readers.values() {
                reader.native().release_map();
            }
            content_reader_layers::release_playback_caches();
            shader_pipeline::artwork::release_caches();
            let cache_path = pipeline_cache_dir(&shell.folders.data).join(crate::gpu_startup::PIPELINE_CACHE_FILE);
            shell.gpu_recycle.start(teardown, &shell.gpu, cache_path, Arc::clone(&shell.wake));
        }
        AppEffect::Files(FilesEffect::Import { token, from }) => {
            let source = from.clone();
            shell.file_job(token, from, "import", Box::new(move |_, _| match crate::theme_file::read(&source) {
                Ok(theme) => (FilesEvent::Imported { token, theme }, None),
                Err(why) => (FilesEvent::NotDone { token, why }, None),
            }));
        }
        AppEffect::Files(FilesEffect::Export { token, theme, to }) => {
            let destination = to.clone();
            shell.file_job(token, to, "export", Box::new(move |published, stopped| match crate::theme_file::write(published, &destination, &theme, stopped) {
                Ok(warning) => (FilesEvent::Exported { token }, warning),
                Err(why) => (FilesEvent::NotDone { token, why }, None),
            }));
        }
        AppEffect::Files(FilesEffect::Store { token, from }) => {
            let (data, source, largest) = (shell.folders.data.clone(), from.clone(), shell.largest_image());
            shell.file_job(token, from, "store", Box::new(move |published, stopped| match crate::theme_file::store_image(published, &data, &source, stopped, largest) {
                Ok((image, warning)) => (FilesEvent::Stored { token, image }, warning),
                Err(why) => (FilesEvent::NotDone { token, why }, None),
            }));
        }
        AppEffect::Library(LibraryEffect::List { token, folder }) => shell.lists_run(token, folder),
        AppEffect::Edits(app_state::library::EditsEffect::Run { token, job }) => {
            let settings = shell.folders.recorder_settings.clone();
            shell.pool.run(move || Done::App(Box::new(AppEvent::Edits(app_state::library::EditsEvent::Done { token, result: crate::library_controls::run(&job, &settings) }))), move |why| Done::App(Box::new(AppEvent::Edits(app_state::library::EditsEvent::Done { token, result: Err(why) }))));
        }
        AppEffect::Layouts(SaveEffect::Write { token, document }) => shell.write(Doc::Layouts, token, *document),
        AppEffect::Settings(SaveEffect::Write { token, document }) => {
            shell.share_folders(&document.0.folders);
            let effective = shell.app.folders();
            let next_dirs = (
                effective.game.unwrap_or_default(),
                effective.user.unwrap_or_default(),
            );
            if content_reader_layers::install_dirs() != next_dirs {
                content_reader_layers::set_install_dirs(next_dirs.0, next_dirs.1);
                content_reader_layers::release_playback_caches();
                let open: Vec<_> = shell.readers.iter().map(|(&role, reader)| (role, std::sync::Arc::clone(reader))).collect();
                for (role, reader) in open {
                    reader.reload_content();
                    if let Some(Campaign::Open { recording, .. }) = shell.app.campaigns().slot(role).map(app_state::session::Slot::state) {
                        let (recording, reader) = (recording.clone(), std::sync::Arc::clone(&reader));
                        let revision = recording.revision.clone();
                        let read = move |revision, levels| Done::App(Box::new(AppEvent::Campaign(role, CampaignEvent::LevelsRead { revision, levels: Box::new(levels) })));
                        let failed = revision.clone();
                        shell.pool.run(move || read(revision, crate::io::map_levels(reader.native(), &recording)), move |why| read(failed, app_state::speeds::MapLevels::Missing(why)));
                    }
                    if !reader.native().holds_complete_analytics() {
                        shell.queue_analytics_refresh(role, &reader, false);
                    }
                }
                shell.readers_rev = shell.readers_rev.wrapping_add(1);
                shell.countries.clear();
                shell.countries_failed.clear();
                shell.countries_asked.clear();
                shell.picker_countries = None;
                shell.groups.clear();
                shell.groups_asked.clear();
                shell.presets_loaded = None;
                shell.presets_asked = None;
                shell.dashboard.forget();
                shell.details.forget();
                shell.battles.forget();
                shell.art.retry();
                shell.redraw = true;
            }
            shell.write(Doc::Settings, token, *document);
        }
        AppEffect::RetryArt => {
            shell.art.retry();
            shell.art_told = None;
            queue.push_back(AppEvent::Notice(NoticeEvent::Dismiss(About::Fact(FLAGS.into()))));
        }
        AppEffect::CheckFolders { token, folders } => {
            let (roots, protection) = (shell.folders.roots.clone(), crate::publish::Protection::of(Vec::new(), &folders, shell.app.session()));
            shell.pool.run(move || Done::App(Box::new(AppEvent::FoldersChecked { token, refused: crate::publish::holding(&roots, &protection) })), move |why| Done::App(Box::new(AppEvent::FoldersChecked { token, refused: Some(why) })));
        }
        AppEffect::Notes(SaveEffect::Write { token, document }) => shell.write(Doc::Notes, token, *document),
        AppEffect::Export(effect) => shell.export_effect(effect, queue),
        AppEffect::Update(effect) => shell.updates.handle(effect, shell.app.settings()),
        AppEffect::Input(InputEffect::Deliver { to, .. }) => {
            if let Some(event) = shell.routing.event.clone() {
                shell.deliver(to, event);
            }
        }
        AppEffect::Input(InputEffect::Released { pointers, keys }) => {
            let at = shell.routing.pointer.unwrap_or(egui::Pos2::ZERO);
            for (owner, _, buttons) in pointers {
                for button in buttons.into_iter().filter_map(crate::input::native) {
                    shell.give(owner, egui::Event::PointerButton { pos: at, button, pressed: false, modifiers: egui::Modifiers::NONE });
                }
                shell.give(owner, egui::Event::PointerGone);
            }
            for (owner, code) in keys {
                if let Some(key) = shell.routing.keys.remove(&code) {
                    shell.give(owner, crate::input::key_released(key));
                }
            }
        }
        AppEffect::Input(InputEffect::Grab(on)) => {
            shell.cursor_grab = Some(on);
            if !on {
                shell.map.release_input();
            }
        }
        AppEffect::Input(InputEffect::Shortcut(Shortcut::Sidebar)) if shell.app.reviewing_folders() => shell.chrome.toggle_sidebar_overlay(),
        AppEffect::Input(InputEffect::Shortcut(Shortcut::Search)) => {
            shell.routing.shortcut_text = shell.app.keymap().chords(Shortcut::Search).iter().find_map(|chord| match chord.key {
                app_state::keys::Key::Char(ch) if !chord.ctrl && !chord.alt => Some(ch),
                _ => None,
            });
            shell.chrome.focus_search();
        }
        AppEffect::Input(InputEffect::Shortcut(Shortcut::FullScreen)) => {
            if shell.app.page() == Location::Map && shell.app.map_place() == Some(MapSurface::Page) {
                shell.window_asks.push(crate::chrome::WindowAsk::FullScreen(shell.full_screen != Some(FullScreen::Main)));
            }
        }
        AppEffect::Input(InputEffect::Shortcut(Shortcut::Expand)) => {
            let focused = match shell.app.input().focus() {
                Surface::Widget(placement) => Some(placement),
                _ => None,
            };
            if let Some(placement) = focused.or(shell.app.expanded()) {
                queue.push_back(AppEvent::Expand(app_state::frame::Expand::Toggle(placement)));
            }
        }
        AppEffect::Input(InputEffect::Shortcut(_)) => {}
        AppEffect::Exit => {
            shell.cancel_opening();
            shell.exit = true;
        }
    }
}
