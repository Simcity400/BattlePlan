use app_state::app::{App, AppEffect};
use app_state::country::{Followed, HeaderEffect};
use app_state::document::{Document, SaveEffect};
use app_state::export::{ExportEffect, Exporting, Job, Preview};
use app_state::files::FilesEffect;
use app_state::input::{Delivery, InputEffect};
use app_state::layout::{BoundCountry, Reads};
use app_state::library::{EditsEffect, LibraryEffect};
use app_state::machine::Machine;
use app_state::map::{MapEffect, MapSurface, PopOutEffect, Shows};
use app_state::map_settings::Choice;
use app_state::pages::{Edit, PageTask, Panel};
use app_state::session::{CampaignEffect, Role, Slot};
use app_state::update::UpdateEffect;
use app_state::widget_defaults::Key;
use playback_clock::Extent;
use serde::Serialize;

pub fn j<T: Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

pub fn extent(extent: Option<Extent>) -> String {
    extent.map_or_else(|| "-".to_owned(), |extent| format!("{}..{}", extent.first, extent.last))
}

fn save<T: Document>(kind: &str, effect: &SaveEffect<T>) -> String {
    let SaveEffect::Write { token, document } = effect;
    format!("{kind} write {} {}", j(token), crate::documents::written(&document.0))
}

pub fn job(job: &Job) -> String {
    let framed = &job.framed;
    let reader = framed.reader.as_ref().map_or_else(|| "-".to_owned(), |reader| format!("{} {} {}", reader.role.0, reader.revision, j(&reader.joins)));
    format!(
        "job {} {} {} {} {} {} framed {} reader {reader} span {} preview {} pending {} opened {} name {} role {} source {} hour {} crop {} changed {} seconds {}",
        j(&job.recording), job.branch, extent(Some(job.extent)), j(&job.target), j(&job.config), j(&job.destination), j(framed), extent(framed.span), j(&framed.preview), j(&framed.pending), j(&framed.opened),
        job.name(), job.source_role(Role(0)).map_or_else(str::to_owned, |role| role.0.to_string()), j(&job.source()), job.preview_hour(), j(&job.default_crop()), job.framing_changed(), j(&job.config.seconds()),
    )
}

fn delivery(input: &Delivery) -> String {
    match input {
        Delivery::Down { pointer, button } => format!("down {} {}", pointer.0, j(button)),
        Delivery::Up { pointer, button } => format!("up {} {}", pointer.0, j(button)),
        Delivery::Move { pointer } => format!("move {}", pointer.0),
        Delivery::Wheel { pointer } => format!("wheel {}", pointer.0),
        Delivery::KeyDown { code, key, mods, repeat } => format!("key {code} {} {} {repeat}", j(key), j(mods)),
        Delivery::KeyUp { code } => format!("key up {code}"),
        Delivery::Text(text) => format!("text {text}"),
        Delivery::Paste(text) => format!("paste {text}"),
        Delivery::Compose(text) => format!("compose {text}"),
    }
}

pub fn effect(effect: &AppEffect) -> String {
    match effect {
        AppEffect::Campaign(role, effect) => {
            let what = match effect {
                CampaignEffect::Open { token, path, joins, revision } => format!("open {} {} {} {}", j(token), j(path), j(joins), j(revision)),
                CampaignEffect::Release { recording } => format!("release {}", j(recording)),
                CampaignEffect::Check { token, revision, paths } => format!("check {} {revision} {}", j(token), j(paths)),
                CampaignEffect::Repoint { recording, path } => format!("repoint {} {}", j(recording), j(path)),
                CampaignEffect::Follow { token, path, joins } => format!("follow {} {} {}", j(token), j(path), j(joins)),
            };
            format!("campaign {} {what}", role.0)
        }
        AppEffect::Header(role, HeaderEffect::Resolve { token, slot, branch, hour }) => format!("header {} resolve {} {slot} {branch} {hour}", role.0, j(token)),
        AppEffect::Header(role, HeaderEffect::Dropped { tag }) => format!("header {} dropped {tag}", role.0),
        AppEffect::Map(surface, effect) => {
            let what = match effect {
                MapEffect::Create { token, generation, camera, showing, kept } => format!("create {} {generation} {} {} {}", j(token), j(camera), j(showing), j(kept)),
                MapEffect::Configure { token, generation, camera } => format!("configure {} {generation} {}", j(token), j(camera)),
                MapEffect::PointerGone => "pointer gone".to_owned(),
                MapEffect::Park { token } => format!("park {}", j(token)),
                MapEffect::Destroy { token } => format!("destroy {}", j(token)),
            };
            format!("map {} {what}", j(surface))
        }
        AppEffect::PopOut(PopOutEffect::Make { token }) => format!("popout make {}", j(token)),
        AppEffect::PopOut(PopOutEffect::NextMonitor { token }) => format!("popout next {}", j(token)),
        AppEffect::PopOut(PopOutEffect::Drop { token }) => format!("popout drop {}", j(token)),
        AppEffect::Files(FilesEffect::Import { token, from }) => format!("files import {} {}", j(token), j(from)),
        AppEffect::Files(FilesEffect::Export { token, theme, to }) => format!("files export {} {} {}", j(token), j(theme), j(to)),
        AppEffect::Files(FilesEffect::Store { token, from }) => format!("files store {} {}", j(token), j(from)),
        AppEffect::Library(LibraryEffect::List { token, folder, remembered, elsewhere }) => format!("library list {} {} {remembered} {}", j(token), j(folder), j(elsewhere)),
        AppEffect::Library(LibraryEffect::Look { token, folder, shelf, moved }) => {
            let mut listed: Vec<String> = shelf.iter().chain(shelf.unread()).map(j).collect();
            listed.sort();
            let moved: Vec<String> = moved.iter().map(|(path, late)| late.as_ref().map_or_else(|| j(path), |late| format!("{} {} {}", j(path), j(&late.entry), j(&late.stamp)))).collect();
            format!("library look {} {} {} / {}", j(token), j(folder), listed.join(" "), moved.join(" "))
        }
        AppEffect::Edits(EditsEffect::Run { token, job }) => format!("edits run {} {} {}", j(token), j(job), job.failed()),
        AppEffect::Notes(effect) => save("notes", effect),
        AppEffect::Layouts(effect) => save("layouts", effect),
        AppEffect::Settings(effect) => save("settings", effect),
        AppEffect::CheckFolders { token, folders } => format!("check folders {} {} {} {}", j(token), j(&folders.game), j(&folders.user), j(&folders.recordings)),
        AppEffect::Export(effect) => match effect {
            ExportEffect::RenderPreview { token, job: held } => format!("export preview {} {}", j(token), job(held)),
            ExportEffect::Pick { token, name, output } => format!("export pick {} {name} {}", j(token), j(output)),
            ExportEffect::Start { token, job: held } => format!("export start {} {}", j(token), job(held)),
            ExportEffect::Cancel { token } => format!("export cancel {}", j(token)),
            ExportEffect::SavePartial { token, job: held } => format!("export partial {} {}", j(token), job(held)),
            ExportEffect::Forget { token } => format!("export forget {}", j(token)),
            ExportEffect::Reveal { path } => format!("export reveal {}", j(path)),
            ExportEffect::Open { path } => format!("export open {}", j(path)),
            ExportEffect::Copy { path } => format!("export copy {}", j(path)),
            ExportEffect::Reframe { gesture, job: held } => format!("export reframe {} {}", j(gesture), job(held)),
        },
        AppEffect::Update(UpdateEffect::Check { token }) => format!("update check {}", j(token)),
        AppEffect::Update(UpdateEffect::Download { token }) => format!("update download {}", j(token)),
        AppEffect::Update(UpdateEffect::Install { token }) => format!("update install {}", j(token)),
        AppEffect::Input(effect) => match effect {
            InputEffect::Deliver { to, input } => format!("input {} {}", j(to), delivery(input)),
            InputEffect::Released { pointers, keys } => {
                let pointers: Vec<String> = pointers.iter().map(|(owner, pointer, buttons)| format!("{} {} {}", j(owner), pointer.0, j(buttons))).collect();
                let keys: Vec<String> = keys.iter().map(|(owner, code)| format!("{} {code}", j(owner))).collect();
                format!("input released {} / {}", pointers.join(","), keys.join(","))
            }
            InputEffect::Shortcut(action) => format!("input shortcut {}", action.id()),
            InputEffect::Grab(on) => format!("input grab {on}"),
        },
        AppEffect::FollowInstall => "follow install".to_owned(),
        AppEffect::RetryArt => "retry art".to_owned(),
        AppEffect::Exit => "exit".to_owned(),
    }
}

fn choice(choice: &Choice) -> String {
    match choice {
        Choice::Switch(switch) => format!("switch {}", j(switch)),
        Choice::Samples => "samples".to_owned(),
        Choice::Texture => "texture".to_owned(),
        Choice::Volume(sound) => format!("volume {}", j(sound)),
        Choice::VisualMods => "mods".to_owned(),
    }
}

fn bound(bound: &BoundCountry) -> String {
    match bound {
        BoundCountry::Unset => "unset".to_owned(),
        BoundCountry::Every => "every".to_owned(),
        BoundCountry::Following(tag) => format!("following {tag}"),
        BoundCountry::Pinned(tag) => format!("pinned {tag}"),
        BoundCountry::Gone(tag) => format!("gone {tag}"),
    }
}

fn followed(followed: Followed<'_>) -> String {
    match followed {
        Followed::Player => "player".to_owned(),
        Followed::Country { tag, slot } => format!("country {tag} {slot}"),
        Followed::Gone { tag, slot } => format!("gone {tag} {slot}"),
    }
}

fn exporting(state: &Exporting) -> String {
    match state {
        Exporting::Idle => "idle".to_owned(),
        Exporting::Configuring { job: held, preview, picking } => {
            let preview = match preview {
                Preview::Stale => "stale".to_owned(),
                Preview::Rendering(token) => format!("rendering {}", j(token)),
                Preview::Shown => "shown".to_owned(),
                Preview::Failed(why) => format!("failed {why}"),
            };
            format!("configuring {preview} {} {}", j(picking), job(held))
        }
        Exporting::Running { job: held, token, progress } => format!("running {} {} {}", j(token), j(progress), job(held)),
        Exporting::Done { job: held, output, warnings, bytes, size } => format!("done {} {} {} {} {}", j(output), j(warnings), j(bytes), j(size), job(held)),
        Exporting::Failed { job: held, why, partial, token } => format!("failed {why} {} {} {}", j(partial), j(token), job(held)),
        Exporting::Saving { job: held, token } => format!("saving {} {}", j(token), job(held)),
        Exporting::Cancelled { job: held } => format!("cancelled {}", job(held)),
    }
}

pub fn view(app: &App, at: usize) -> String {
    let mut out = Vec::new();
    let mut say = |name: &str, text: String| out.push(format!("{name}: {text}"));
    say("place", format!("{} {} {}", j(&app.page()), app.reviewing_folders(), app.changes()));
    let (surface, scale, chosen) = (app.speed_surface(), app.speed_scale(), app.chosen_speed());
    let speed = app.playback().speed();
    say("clock", format!("{} {} {} {} {} {}", j(&app.sample().map(|sample| sample.generation)), app.playback().can_play(), j(&app.playback().replays_from()), speed.is_preset(), j(&app.slot_mode(1)), j(&app.map_borrowed())));
    say("speed", format!("{} {} {} {:?} {}", surface.speed_name(), scale.spoken(chosen), scale.hover((at % 5 + 1) as u8), scale.level_of(chosen), scale.missing().unwrap_or("-")));
    let (tag, slot) = app.map_observer();
    say("observer", format!("{} {}", j(&tag), j(&slot)));
    say("map options", j(&app.map_options()));
    let write = app.map_write();
    say("map write", format!("{:?} {} {}", write.status, j(&write.why), write.unsaved.iter().map(choice).collect::<Vec<_>>().join(",")));
    let map = app.map();
    say("map", format!("{} {} {} {}", map.generation(), j(map.kept()), j(map.feedback()), j(map.camera())));
    let shows = |surface: MapSurface| match app.map_shows(surface) {
        Shows::Live => "live".to_owned(),
        Shows::Plate { at } => format!("plate {}", j(&at)),
        Shows::Nothing => "nothing".to_owned(),
    };
    say("shows", [MapSurface::Page, MapSurface::Battle, MapSurface::PopOut].map(shows).join(","));
    let pages = app.pages();
    let task = match pages.task() {
        PageTask::Idle => "idle".to_owned(),
        PageTask::Renaming { page, label } => format!("renaming {} {label}", page.0),
        PageTask::Deleting { page } => format!("deleting {}", page.0),
    };
    let panel = match pages.edit(pages.shown()) {
        Edit::Viewing => "viewing".to_owned(),
        Edit::Editing { panel: Panel::Closed, .. } => "closed".to_owned(),
        Edit::Editing { panel: Panel::Picker { query, chosen }, .. } => format!("picker {query} {}", j(chosen)),
        Edit::Editing { panel: Panel::ConfirmDiscard, .. } => "discard".to_owned(),
        Edit::Editing { panel: Panel::ConfirmReset, .. } => "reset".to_owned(),
    };
    let place = pages.place();
    say("pages", format!("{task} {panel} {} {} {} {}", place.page.0, place.layout.0, place.era, pages.at_defaults()));
    say("placements", j(pages.placements()));
    let key = Key::EVERY[at % Key::EVERY.len()];
    let overriding: Vec<String> = pages.overriding(key).iter().map(|held| format!("{} {} {} {}", held.page.0, held.layout.0, held.placement.0, j(&held.option))).collect();
    let widgets = app.settings().value().widgets.clone();
    say("overriding", format!("{} {} {} {} {}", key.id(), overriding.join(","), key.switched(), key.value_label(widgets.token(key)), j(&widgets.table_ranks())));
    if let Some(first) = pages.placements().first() {
        let room = app.page_room();
        let cell = app_state::layout::Cell { y: first.cell.y + 3, x: app_state::share::Share::new(at as u32 % 4, 4), ..first.cell };
        let seen = pages.fitted(room);
        say("moved", j(&pages.preview(room, &seen, first.id, cell)));
    }
    for placement in pages.placements() {
        let player = (at % 2 == 0).then_some("GER");
        let resolved = app.resolve_country(placement, player).map_or_else(|| "-".to_owned(), |resolved| format!("{} {}", resolved.option, bound(&resolved.bound)));
        let catalogue = pages.catalogue();
        let header = app.followed(app.role_for(placement.reads));
        let named = catalogue.named_title(placement).map_or_else(|| "-".to_owned(), |title| title.into_owned());
        let own: Vec<bool> = catalogue.view(&placement.view).map(|entry| entry.options.iter().map(|option| app_state::layout::Catalogue::overridden(placement, option)).collect()).unwrap_or_default();
        say("widget", format!("{} {resolved} {} {} {} {} {} {named}", placement.id.0, j(&own), j(&placement.stacked()), catalogue.follows_header(placement), j(&catalogue.unavailable(placement)), j(&catalogue.effective_options(placement, header, player))));
    }
    let export = app.export();
    say("export", format!("{} {} {} {} {}", export.behind(), j(&export.selected()), export.can_undo(), export.can_redo(), exporting(export.state())));
    if let Exporting::Configuring { job: held, .. } = export.state() {
        let shift = at as f32 % 7.0 / 10.0;
        let crop = app_state::export::Crop { x: shift, y: 0.1, width: 0.5, height: 0.6 };
        say("framing", j(&held.fixed_framing(crop, app_state::map::Place { x: 1.0, z: 2.0, height: 300.0 }, 1.5)));
    }
    let theme = app.theme();
    say("theme", format!("{} {} {}", j(&theme.unsaved()), j(&theme.draft()), j(&theme.half())));
    let details = app.details();
    say("details", format!("{} {} {} {} {}", details.kind(), j(details.windows()), details.leased(), j(&details.viewport()), j(&details.shown())));
    let withheld: Vec<bool> = details.windows().iter().map(app_state::details::Window::withheld).collect();
    let visible: Vec<_> = details.visible().map(|window| window.id).collect();
    let sought = details.find(["battle", "leader"][at % 2], &format!("s{}", at % 3), (at % 4) as i32).map(|window| window.id);
    let fitted = details.fits(app_state::details::Area::new(at as f32 * 9.0 - 200.0, 600.0, 420.0, 300.0));
    say("opening", format!("{} {} {} {} {}", j(&details.waiting().map(|window| window.id)), j(&visible), j(&withheld), j(&sought), j(&fitted)));
    say("top", format!("{} {}", j(&details.top().map(|window| window.id)), extent(app.timeline_span())));
    let prompt = app.prompt().map_or_else(|| "-".to_owned(), |prompt| format!("{} | {} | {} | {} | {} {}", prompt.title, prompt.detail, prompt.discard, prompt.keep, prompt.save, prompt.loses));
    say("leaving", format!("{} {prompt}", j(&app.leaving().due())));
    say("files", j(&app.files().job()));
    let shelf = app.library().shelf().cloned().unwrap_or_default();
    let labels: Vec<&str> = (0..shelf.len()).map(|at| shelf.label(at)).collect();
    let known: Vec<bool> = shelf.iter().map(|entry| shelf.knows(&entry.path)).collect();
    say("library", format!("{} {} {} {} {} {}", app.library().read_once(), j(&app.edits().renamed()), app.edits().busy(), j(&shelf.pinned(app.notes().value())), j(&labels), j(&known)));
    say("update", format!("{} {}", j(app.update().release_notes()), j(&app.update().install_refusal())));
    let input = app.input();
    say("input", format!("{} {} {} {}", j(&input.grab()), input.speed_keys(), input.typing(), input.recording()));
    let (folders, asked) = (app.folders(), app.asked_folders().cloned().unwrap_or_default());
    say("folders", [folders.game, folders.user, folders.recordings, asked.game, asked.user, asked.recordings].map(|folder| j(&folder)).join(" "));
    say("scale", format!("{} {} {}", app.interface_scale(), j(&app.stepped_interface_scale(2)), j(&app.stepped_interface_scale(-1))));
    let axis = app.compare().map(|compare| compare.axis());
    say("axis", extent(axis));
    for (role, slot) in app.campaigns().roles() {
        let selection = slot.selection();
        let read = app.read_by(Reads::Role(role)).map_or_else(|| "-".to_owned(), |(branch, now)| format!("{} {}", branch.id, j(&now)));
        let offset = app.compare().and_then(|compare| compare.offset(role));
        let assignable = app.campaigns().assignable(role).map_or_else(|refusal| refusal.0, |()| "assignable".to_owned());
        say("slot", format!("{} {} {read} {} {assignable} {} {}", role.0, j(&selection), j(&offset), followed(app.followed(role)), app.header_choosing(role)));
        let Some((recording, _)) = Slot::shown(slot) else { continue };
        let to: Vec<String> = recording.branches.iter().map(|branch| j(&app.history_destination(branch))).collect();
        let colour = app.notes().value().colour(&recording.id, "axis").map(|rgb| [rgb.0, rgb.1, rgb.2]);
        say("histories", format!("{} {} {} {} {}", to.join(","), j(&app.notes().value().country_colours(&recording.id)), app.notes().value().name(recording), j(&colour), j(&app.edits().flag(&recording.id))));
    }
    say("resolving", app.header_resolving().to_string());
    out.join("\n")
}
