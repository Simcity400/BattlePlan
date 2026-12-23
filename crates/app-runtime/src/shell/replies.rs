use super::*;

fn offered(shell: &mut Shell, event: &AppEvent) {
    if shell.agent_file.is_some()
        && let Outcome::Refused(refusal) = shell.app.clone().step(event.clone())
    {
        refused(shell, refusal.0);
    }
}

fn refused(shell: &mut Shell, why: String) {
    if let Some(file) = &mut shell.agent_file {
        file.refused = Some(app_agent::Failure::failed("ui.fileRefused", why));
    }
}

pub(super) fn apply(shell: &mut Shell, done: Done) {
    let mut queue = VecDeque::new();
    if matches!(done, Done::Chosen { .. } | Done::PickedRecording { .. } | Done::Picked { .. } | Done::InvalidGame | Done::EncoderPicked(_) | Done::ExportPicked { .. })
        && let Some(file) = &mut shell.agent_file
    {
        file.answers_due = file.answers_due.saturating_sub(1);
    }
    match done {
        Done::Opened { role, token, result: Ok(opened) } => {
            dashboard_base::stamps::first("open: ready");
            let entry = if shell.opening.get(&role).is_some_and(|entry| entry.token == token) { shell.opening.remove(&role) } else { None };
            let (recording, reader, mut prewarmed, mut art_loader) = *opened;
            shell.follow_install();
            let moved_on = entry.and_then(|entry| entry.content.get().cloned()).is_some_and(|with| with != content_reader_layers::install_dirs());
            if moved_on {
                reader.reload_content();
                (prewarmed, art_loader) = (None, None);
            }
            let followed = shell.app.campaigns().slot(role).is_some_and(|slot| matches!(slot.state(), Campaign::Open { following: Some(following), .. } if following.token == token));
            let previous = shell.readers.insert(role, Arc::clone(&reader));
            shell.readers_rev = shell.readers_rev.wrapping_add(1);
            let stale = shell.step(AppEvent::Campaign(role, CampaignEvent::Opened { token, recording }), &mut queue);
            let open = shell.app.campaigns().slot(role).is_some_and(|slot| matches!(slot.state(), Campaign::Open { .. }));
            let held = shell.readers.get(&role).is_some_and(|held| Arc::ptr_eq(held, &reader));
            if stale.is_none() && open && held {
                shell.counts.readers_opened += 1;
                shell.content_changed.remove(&role);
                if moved_on {
                    shell.read_levels(role, &reader);
                }
                if followed && previous.is_some() {
                    shell.counts.readers_released += 1;
                    shell.dashboard.refresh_not_up_to_date(role);
                }
                shell.prewarmed.remove(&role);
                if let Some(warmed) = prewarmed {
                    if let Some((list, (first, last))) = warmed.countries {
                        let scope = CountryScope { role, reader: Arc::downgrade(&reader), content_gen: reader.content_generation(), branch: warmed.branch, hour: warmed.hour, first, last };
                        shell.countries_failed.remove(&role);
                        answered(&mut shell.countries, scope, Some(list));
                    }
                    if let Some(groups) = warmed.groups {
                        shell.groups.insert(role, (Arc::downgrade(&reader), reader.content_generation(), warmed.branch, groups));
                    }
                    if !warmed.deliveries.is_empty() {
                        shell.prewarmed.insert(role, (Arc::downgrade(&reader), warmed.branch, warmed.deliveries));
                    }
                }
                if let Some(art_loader) = art_loader {
                    shell.prewarmed_art = Some(art_loader);
                }
                if shell.keep_shared_caches {
                    shell.cancel_analytics_refresh(role);
                } else {
                    match reader.native().views() {
                        recorder_forms::recorded::Views::Stale { .. } => shell.queue_analytics_refresh(role, &reader, false),
                        recorder_forms::recorded::Views::Updating => shell.queue_analytics_refresh(role, &reader, true),
                        _ => shell.cancel_analytics_refresh(role),
                    }
                }
            } else {
                shell.counts.readers_stale += 1;
                if held {
                    match previous {
                        Some(previous) => shell.readers.insert(role, previous),
                        None => shell.readers.remove(&role),
                    };
                    shell.readers_rev = shell.readers_rev.wrapping_add(1);
                }
            }
        }
        Done::IdeaPresets { key, presets } => {
            if shell.presets_asked == Some(key) {
                shell.presets_asked = None;
            }
            shell.caches_releasing.remove(&key.1);
            if shell.app.campaigns().shown_role().and_then(|role| shell.readers.get(&role).map(|reader| (role, Arc::as_ptr(reader) as usize, reader.content_generation()))) == Some(key) {
                shell.presets_loaded = Some(key);
                shell.app.set_recording_presets(presets);
                shell.redraw = true;
            }
        }
        Done::FeedCounts { key, result } => {
            if shell.feed_counts_asked == Some(key) {
                shell.feed_counts_asked = None;
            }
            if let Err(why) = result {
                if let Some(reader) = shell.readers.get(&key.0).filter(|r| Arc::as_ptr(r) as usize == key.1) {
                    reader.record_feed_kind_counts_error(key.2, why.clone());
                }
                shell.post(About::Fact("Event feed counts".into()), why, Dismissal::ByUser);
            }
            shell.redraw = true;
        }
        Done::CachesReleased(ptrs) => {
            for ptr in ptrs {
                shell.caches_releasing.remove(&ptr);
            }
        }
        Done::TabWarmed { id, key, page, completed } => {
            let is_current = shell.tab_prewarm.in_flight.as_ref().is_some_and(|(cur, ..)| *cur == id);
            if is_current {
                shell.tab_prewarm.in_flight = None;
            }
            if is_current && completed && shell.tab_prewarm.key.as_ref() == Some(&key) {
                shell.tab_prewarm.warmed.insert(page);
                shell.due_for("tab prewarm", 0.15);
            }
        }
        Done::Opened { role, token, result: Err(Unopened { why, gone }) } => {
            if shell.opening.get(&role).is_some_and(|entry| entry.token == token) {
                shell.opening.remove(&role);
            }
            match shell.app.campaigns().slot(role).map(app_state::session::Slot::state) {
                Some(Campaign::Opening { path, .. }) => shell.answers.doubt(path),
                Some(Campaign::Open { recording, following: Some(_), .. }) => shell.answers.doubt(&recording.path),
                _ => {}
            }
            shell.step(AppEvent::Campaign(role, CampaignEvent::NotOpened { token, why, gone }), &mut queue);
        }
        Done::LibraryShown { token, shelf } => {
            dashboard_base::stamps::first("library: shown");
            let unanswered = shell.app.library().folder().is_some_and(|folder| shell.answers.holds_up(folder));
            shell.startup_listing &= shelf.is_empty() && !unanswered;
            shell.step(AppEvent::Library(LibraryEvent::Reading { token, shelf }), &mut queue);
        }
        Done::Looked { token, shelf, reading } => shell.step(AppEvent::Library(LibraryEvent::Looked { token, shelf, reading }), &mut queue).map_or((), drop),
        Done::Listed { token, born, result } => {
            dashboard_base::stamps::first("library: ready");
            shell.startup_listing = false;
            if result.is_ok() {
                shell.watch_failed = None;
                if shell.watcher.as_ref().is_some_and(|watcher| watcher.born() != born)
                    && let Some(old) = shell.watcher.take()
                {
                    shell.retire(old);
                    shell.watching = None;
                }
            }
            let event = match result {
                Ok((shelf, reading)) => LibraryEvent::Listed { token, shelf, reading },
                Err(why) => {
                    if let Some(folder) = shell.app.library().folder() {
                        shell.answers.doubt(folder);
                    }
                    LibraryEvent::NotListed { token, why }
                }
            };
            shell.step(AppEvent::Library(event), &mut queue);
        }
        Done::App(event) => shell.step(*event, &mut queue).map_or((), drop),
        Done::Flags(Ok(flags)) => shell.step(AppEvent::Edits(app_state::library::EditsEvent::Loaded(flags)), &mut queue).map_or((), drop),
        Done::Flags(Err(why)) => shell.post(About::Fact(crate::library_controls::FLAGS.into()), why, Dismissal::ByUser),
        Done::Filed { destination, event, warning } => {
            shell.lane.done(&destination);
            if let Some(warning) = warning {
                shell.post(About::Fact(format!("{UNCONFIRMED} {}", destination.display())), format!("{UNCONFIRMED}: {}: {warning}", destination.display()), Dismissal::ByUser);
            }
            let event = match event {
                FilesEvent::Imported { token, theme } => match shell.app.settings().value().themes.iter().find(|saved| saved.id == theme.id) {
                    Some(saved) => FilesEvent::NotDone { token, why: format!("{} “{}”; edit that one, or change the file and import it again.", crate::theme_file::ALREADY_SAVED, saved.name) },
                    None => FilesEvent::Imported { token, theme },
                },
                other => other,
            };
            let failed = match &event {
                FilesEvent::NotDone { why, .. } => shell.app.files().job().map(|job| (app_state::files::failure(job), why.clone())),
                _ => None,
            };
            shell.step(AppEvent::Files(event), &mut queue);
            if let Some((title, why)) = failed.filter(|_| shell.app.location() != Location::Settings(app_state::app::Section::Appearance)) {
                shell.post(About::Fact(FILE_JOB.into()), format!("{title} {why}"), Dismissal::ByUser);
            }
            shell.pump();
        }
        Done::Chosen { job: Some(job) } => {
            let start = AppEvent::Files(FilesEvent::Start(job));
            offered(shell, &start);
            if let Some(file) = &mut shell.agent_file {
                file.job = true;
            }
            shell.act(start);
        }
        Done::Chosen { job: None } => {}
        Done::PickedRecording { path: Some(path), replace_failed } => {
            shell.chrome.dismiss_archive();
            offered(shell, &AppEvent::Open(path.clone()));
            shell.act(AppEvent::Open(path));
            if let Some((role, old)) = replace_failed
                && matches!(shell.app.campaigns().slot(role).map(|slot| slot.state()), Some(Campaign::Failed { path, .. }) if path == &old)
            {
                shell.act(AppEvent::Campaign(role, CampaignEvent::Close));
            }
        }
        Done::PickedRecording { path: None, .. } => {}
        #[cfg(windows)]
        Done::RecorderPanel(Ok(())) => shell.act(AppEvent::Notice(NoticeEvent::End(About::Fact(crate::recorder_launch::RECORDER.into())))),
        #[cfg(windows)]
        Done::RecorderPanel(Err(why)) => shell.post(About::Fact(crate::recorder_launch::RECORDER.into()), why, Dismissal::ByUser),
        Done::Forgotten(Ok(())) => {}
        Done::Forgotten(Err(why)) => shell.post(About::Fact(BACKDROP_IMAGE.into()), why, Dismissal::ByUser),
        Done::Backdrop { name, result } => {
            let about = About::Fact(BACKDROP_IMAGE.into());
            let shown = shell.look.theme.images().any(|held| held == name) && !shell.backdrop_pixels.iter().any(|held| held.name == name);
            match result {
                _ if !shown => {}
                Err(why) => shell.post(about, why, Dismissal::BySender),
                Ok(pixels) => {
                    shell.backdrop_pixels.push(pixels);
                    shell.drain([AppEvent::Notice(NoticeEvent::End(about))].into());
                    shell.dress();
                    shell.redraw = true;
                }
            }
        }
        Done::SharedFolders(seen) => shell.shared_folders_seen(*seen, &mut queue),
        Done::GameKeys { wanted, read } => {
            if shell.keybinds_asked.as_ref().is_some_and(|asked| Arc::ptr_eq(asked, &wanted)) {
                shell.keybinds_asked = None;
                shell.keybinds = Some(((*wanted).clone(), read));
                shell.keys_cached = None;
                shell.keys_pass();
            }
        }
        Done::Written { doc, token, destination, result, shared } => {
            shell.lane.done(&destination);
            if let Some(written) = shared {
                shell.folders_shared(written);
            }
            let about = About::Fact(format!("{UNCONFIRMED} {}", doc.name()));
            match &result {
                Ok(Some(warning)) => {
                    shell.unconfirmed.insert(doc, warning.clone());
                    shell.post(about, format!("{UNCONFIRMED}: the {}: {warning}", doc.name()), Dismissal::ByUser);
                }
                Ok(None) => {
                    if shell.unconfirmed.remove(&doc).is_some() {
                        shell.drain([AppEvent::Notice(NoticeEvent::End(about))].into());
                    }
                }
                Err(_) => {}
            }
            let event = match doc {
                Doc::Settings => AppEvent::SettingsWrite(saved(token, result)),
                Doc::Layouts => AppEvent::LayoutsWrite(saved(token, result)),
                Doc::Notes => AppEvent::NotesWrite(saved(token, result)),
                Doc::Simulator => AppEvent::Simulator(app_state::simulator::SimulatorEvent::Write(saved(token, result))),
            };
            shell.step(event, &mut queue);
            if doc == Doc::Settings {
                shell.updates.settings_written(shell.app.settings());
            }
            shell.pump();
        }
        Done::Delivered { generation, deliveries, .. } => {
            dashboard_base::stamps::first("first answers applied");
            shell.dashboard.arrived(generation, deliveries);
        }
        Done::Skipped { generation, requests, .. } => shell.dashboard.skipped(generation, &requests),
        Done::InvalidGame => {
            refused(shell, dashboard_core::config::MISSING_GAME.into());
            shell.post(About::Fact(app_state::app::FOLDER_REFUSED.into()), dashboard_core::config::MISSING_GAME.into(), Dismissal::ByUser);
        }
        Done::Picked { folder, path: Some(path) } => {
            if folder == crate::settings_page::Folder::Game {
                let refused = About::Fact(app_state::app::FOLDER_REFUSED.into());
                if shell.app.notices().about(&refused).is_some_and(|notice| notice.text == dashboard_core::config::MISSING_GAME) {
                    queue.push_back(AppEvent::Notice(NoticeEvent::Dismiss(refused)));
                }
            }
            let next = AppEvent::Settings(folder.with(shell.app.settings().value(), Some(path)));
            offered(shell, &next);
            shell.step(next, &mut queue);
        }
        Done::Picked { path: None, .. } => {}
        Done::LastResortFonts => {
            let families = shell.look.families.clone();
            dashboard_base::stamps::span("fonts: refont with system CJK", || {
                shell.chrome.refont(&families);
                if let Some(chrome) = &mut shell.popout_chrome {
                    chrome.refont(&families);
                }
            });
            shell.restyle_key = None;
            shell.redraw = true;
        }
        Done::Fonts(catalogue) => {
            shell.installed = catalogue.map_or(Installed::Unasked, Installed::Ready);
            shell.redraw = true;
        }
        Done::Detected(found) => {
            let safe = safe_detected(found, &shell.folders.roots, shell.app.session());
            if safe.is_empty() {
                shell.post(About::Fact(DETECT.into()), FOLDERS_NOT_FOUND.into(), Dismissal::ByUser);
            } else {
                let mut next = shell.app.settings().value().clone();
                let rescan = next.folders.game.is_some() && next.folders.user.is_some();
                if (rescan || next.folders.game.is_none()) && safe.game.is_some() {
                    next.folders.game = safe.game;
                }
                if (rescan || next.folders.user.is_none()) && safe.user.is_some() {
                    next.folders.user = safe.user;
                }
                if next.folders != shell.app.settings().value().folders {
                    shell.step(AppEvent::Settings(next), &mut queue);
                } else if !rescan {
                    shell.post(About::Fact(DETECT.into()), FOLDERS_NOT_FOUND.into(), Dismissal::ByUser);
                }
            }
        }
        Done::Held => {}
        Done::CacheSize { visit, result } if visit == shell.diagnostics_visit => {
            shell.cache = Some(match result {
                Ok((bytes, unreadable)) => CacheMeasure::Measured { bytes, unreadable },
                Err(why) => CacheMeasure::Failed(why),
            });
            shell.redraw = true;
        }
        Done::CacheSize { .. } => {}
        Done::VisualMods { folders, asked, result } => {
            shell.visual_mods.take(folders, asked, result);
            shell.redraw = true;
        }
        Done::GameSettings { asked, result, map_scale } => {
            if shell.game_asked.as_ref() == Some(&asked) {
                shell.game_asked = None;
            }
            shell.game_settings.take(asked, result, map_scale);
            shell.redraw = true;
        }
        Done::Header { role, event } => shell.step(AppEvent::Header(role, event), &mut queue).map_or((), drop),
        Done::FolderAnswered { folder, answer } => {
            use crate::folder_answers::{Answer, unanswered};
            let about = About::Fact(format!("folder that doesn’t answer {}", folder.display()));
            match answer {
                Answer::Waiting => {}
                Answer::HoldsOwnData(_) => shell.step(AppEvent::FolderAside(folder), &mut queue).map_or((), drop),
                Answer::Reached => {
                    queue.push_back(AppEvent::Notice(NoticeEvent::End(about)));
                    queue.push_back(AppEvent::Notice(NoticeEvent::Dismiss(About::Fact(FLAGS.into()))));
                    shell.follow_install();
                    shell.redraw = true;
                }
                Answer::Unreached => {
                    let used = shell.app.folders();
                    if used.game.as_ref() == Some(&folder) || used.user.as_ref() == Some(&folder) {
                        shell.post(about, format!("{} What BattlePlan reads from it stays missing. It is asked again when you open a campaign.", unanswered(&folder)), Dismissal::ByUser);
                    }
                }
            }
        }
        Done::Levels { role, content_gen, revision, levels } => {
            if shell.readers.get(&role).is_some_and(|reader| reader.content_generation() == content_gen) {
                let _ = shell.step(AppEvent::Campaign(role, CampaignEvent::LevelsRead { revision, levels: Box::new(levels) }), &mut queue);
                shell.redraw = true;
            }
        }
        Done::Groups { role, reader, content_gen, branch, result } => {
            shell.groups_asked.remove(&(role, branch));
            if shell.readers.get(&role).is_some_and(|current| reader.ptr_eq(&Arc::downgrade(current)) && current.content_generation() == content_gen) {
                shell.groups.insert(role, (reader, content_gen, branch, result));
            }
            shell.redraw = true;
        }
        Done::Countries { scope, picker, result } => {
            if shell.countries_asked.get(&scope.role) == Some(&scope) {
                shell.countries_asked.remove(&scope.role);
            }
            let current = shell.readers.get(&scope.role).is_some_and(|reader| {
                scope.reader.ptr_eq(&Arc::downgrade(reader))
                    && reader.content_generation() == scope.content_gen
                    && !reader.superseded()
            });
            match result {
                _ if !current => {}
                Ok((list, (first, last))) => {
                    shell.countries_failed.remove(&scope.role);
                    let scope = CountryScope { first, last, ..scope };
                    if picker {
                        shell.picker_countries = Some((scope, list));
                    } else {
                        answered(&mut shell.countries, scope, Some(list));
                    }
                }
                Err(why) => {
                    shell.countries_failed.insert(scope.role, (scope.clone(), why.clone()));
                    if !picker {
                        answered(&mut shell.countries, scope, None);
                    }
                    shell.post(About::Fact(crate::header::HEADER.into()), why, Dismissal::ByUser);
                }
            }
            shell.redraw = true;
        }
        Done::ChromeArt { source, .. } if source != shell.art.token() => {}
        Done::HeaderShield { source, art, size, result } => shell.header_shield_done(source, art, size, result),
        Done::ChromeArt { source, art, size, result } => {
            if let Ok(Some(note)) = result.as_ref().map(|image| image.fallback.as_ref()) {
                *shell.art.fallbacks.entry(note.clone()).or_default() += 1;
            }
            let context = shell.chrome.context().clone();
            if let Some(held) = shell.chrome_art.get_mut(&(source, Arc::clone(&art), size)) {
                held.shown = Some(result.map(|image| context.load_texture(format!("flag {source} {art} {}x{}", size[0], size[1]), egui::ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba), egui::TextureOptions::LINEAR)));
                shell.redraw = true;
            }
        }
        Done::Aircraft(result) => {
            if shell.aircraft.finish(result) {
                shell.redraw = true;
            }
        }
        Done::BattleLinked { id, result } => {
            let result = match result {
                Ok(linked) => linked,
                Err(why) => Err(why),
            };
            shell.battles.linked(id, result);
            shell.redraw = true;
        }
        Done::SinkingResolved { id, result } => {
            shell.battles.sinking_resolved(id, result);
            shell.redraw = true;
        }
        Done::LandCourse { id, result } => {
            shell.battles.land_course_loaded(id, result);
            shell.redraw = true;
        }
        Done::NavalDetail { id, result } => {
            shell.battles.naval_detail_loaded(id, result);
            shell.redraw = true;
        }
        Done::BattleRows { id, result } => {
            shell.battles.rows_loaded(id, result);
            shell.redraw = true;
        }
        Done::NavalHover { ticket, read } => {
            if shell.naval_hover.arrived(ticket, read) {
                shell.redraw = true;
            }
        }
        Done::GameComposed(reply) => {
            if shell.games.composed(reply) {
                shell.redraw = true;
            }
        }
        Done::Staged(reply) => {
            let (device, queue, format) = (shell.gpu.map.device.clone(), shell.gpu.map.queue.clone(), shell.gpu.format);
            if shell.stage.arrived(*reply, &device, &queue, format) {
                shell.redraw = true;
            }
        }
        Done::LeaderDossier { id, ticket, arrivals, result } => {
            let more_come = shell.more_results_come();
            let changed = match result {
                Ok(read) => shell.leaders.loaded(id, ticket, read),
                Err(why) => shell.leaders.waits_for_results(id, ticket, arrivals, more_come) || shell.leaders.loaded(id, ticket, app_state::details::Read::Failed(why)),
            };
            if changed {
                shell.redraw = true;
            }
        }
        Done::ReaderWindow { id, ticket, handle, facts, links } => {
            if shell.reader_windows.loaded(id, ticket, handle, links) {
                shell.details.replace(id, Arc::new(facts));
                shell.redraw = true;
            }
        }
        Done::ExportPicked { token, path } => {
            let picked = AppEvent::Export(ExportEvent::Picked { token, path });
            offered(shell, &picked);
            queue.push_back(picked);
        }
        Done::BattleBackdrop { id, key, result } => match result {
            Ok(shot) => shell.backdrop_drawn(id, key, &shot),
            Err(why) => {
                shell.battles.backdrop_failed(id, key);
                crate::missing::met("Battle backdrop", &why, None);
            }
        },
        Done::MapStill { work, result } => {
            if shell.map_still.as_mut().is_some_and(|held| held.finish(work, result, shell.chrome.context())) {
                shell.redraw = true;
            }
        }
        Done::ExportThumb { framing, shot } => {
            shell.export_thumb_busy = false;
            if let Some((_, slot)) = shell.export_thumbs.iter_mut().find(|(held, _)| *held == framing)
                && let Ok(shot) = shot
            {
                let image = egui::ColorImage::from_rgba_unmultiplied([shot.width as usize, shot.height as usize], &shot.rgba);
                *slot = Some(shell.chrome.context().load_texture(format!("export framing {}", framing.hour), image, egui::TextureOptions::LINEAR));
            }
            shell.redraw = true;
        }
        Done::ExportUnits { key, units } => {
            if let Some((held, slot)) = shell.export_units.as_mut()
                && *held == key
            {
                *slot = Some(units);
                shell.redraw = true;
            }
        }
        Done::ExportNeed { id, need } => {
            if let Some(probe) = shell.export_need.as_mut().filter(|probe| probe.id == id) {
                probe.need = Some(need);
                shell.redraw = true;
            }
        }
        Done::ExportPreviewed { token, result, render_ms } => match result {
            Ok(preview) => {
                if shell.step(AppEvent::Export(ExportEvent::PreviewShown { token }), &mut queue).is_none() {
                    shell.sync_export_source();
                    shell.export_bands = preview.bands.clone();
                    shell.export_counts = Some(preview.counts);
                    shell.export_facts.clone_from(&preview.facts);
                    if let Some(place) = preview.place {
                        queue.push_back(AppEvent::Export(ExportEvent::Placed(place)));
                    }
                    shell.export_shot = Some((token, preview));
                    shell.export_preview_render_ms = Some(render_ms);
                    shell.redraw = true;
                }
            }
            Err(why) => queue.push_back(AppEvent::Export(ExportEvent::PreviewFailed { token, why })),
        },
        Done::Exported { token, result } => {
            if shell.exporting.as_ref().is_some_and(|running| running.token == token) {
                shell.exporting = None;
            }
            match result {
                Ok((finished, bytes)) => queue.push_back(AppEvent::Export(ExportEvent::Finished { token, bytes, output: finished.path, warnings: finished.warnings, size: Some(finished.size) })),
                Err((why, held)) => {
                    let partial = held.as_ref().map(|held| held.through());
                    shell.export_held = held.map(|held| (token, held));
                    queue.push_back(AppEvent::Export(ExportEvent::NotFinished { token, why, partial }));
                }
            }
        }
        Done::ExportPartial { token, result } => match result {
            Ok((saved, bytes)) => queue.push_back(AppEvent::Export(ExportEvent::Finished { token, bytes, output: saved.path, warnings: saved.warning.into_iter().collect(), size: None })),
            Err(why) => queue.push_back(AppEvent::Export(ExportEvent::NotFinished { token, why, partial: None })),
        },
        Done::ExportProbed(note) => shell.export_encoder = Some(note),
        Done::EncodersProbed { backend, found } => {
            if shell.encoders.as_ref().is_some_and(|(probed, _)| *probed == backend) {
                shell.encoders = Some((backend, Some(found)));
            }
        }
        Done::EncoderPicked(Some(path)) => {
            let mut next = shell.app.settings().value().clone();
            next.export_backend = app_state::settings::ExportBackend::Ffmpeg(Some(path));
            let next = AppEvent::Settings(next);
            offered(shell, &next);
            shell.step(next, &mut queue);
        }
        Done::EncoderPicked(None) => {}
        Done::ExportSummarized { key, summary } => {
            if let (Some(key), Some((counted, held))) = (key, shell.export_summary.as_mut())
                && *counted == key
            {
                *held = summary;
            }
        }
        Done::ExportRevealed(result) => {
            if let Err(why) = result {
                shell.post(About::Fact(EXPORT.into()), why, Dismissal::ByUser);
            }
        }
        Done::Panicked { job, why, then } => {
            shell.post(About::Fact(format!("{job} job")), why, Dismissal::ByUser);
            replies::apply(shell, *then);
        }
        Done::Art(done) => {
            let queue = shell.gpu.queue().clone();
            if let Some(why) = shell.art.reply(done, &mut shell.renderer, &queue) {
                shell.post(About::Fact(FLAGS.into()), why, Dismissal::ByUser);
            }
            shell.redraw = true;
        }
        Done::Watching { folder, result } => match result {
            Ok(Some(watcher)) if shell.watching.as_ref() == Some(&folder) => {
                shell.watcher = Some(watcher);
                shell.refreshes += 1;
            }
            Ok(Some(stale)) => shell.retire(stale),
            Ok(None) => {
                if shell.watching.as_ref() == Some(&folder) {
                    shell.watching = None;
                    shell.watch_failed = Some(folder);
                }
            }
            Err(why) => {
                if shell.watching.as_ref() == Some(&folder) {
                    shell.watching = None;
                    shell.watch_failed = Some(folder);
                }
                shell.post(About::Fact(WATCHER.into()), why, Dismissal::ByUser);
            }
        },
    }
    shell.drain(queue);
}
