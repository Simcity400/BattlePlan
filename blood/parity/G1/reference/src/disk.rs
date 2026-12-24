use std::path::Path;

use app_base::publish::{Protection, Published, never};
use app_state::document::{Document, Stored};
use app_state::notice::{Restored, Unreadable};
use app_state::session::CampaignNotes;
use app_state::settings::Settings;

use crate::Sheet;
use crate::tell::j;

fn load<T: Document>(path: &Path) -> Restored<T> {
    match std::fs::read(path) {
        Ok(bytes) => crate::documents::restored(&bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Restored::Missing,
        Err(error) => Restored::Unreadable(Unreadable::Damaged(error.to_string())),
    }
}

fn told<T: Document>(loaded: &Restored<T>) -> String {
    match loaded {
        Restored::Missing => "missing".to_owned(),
        Restored::Read(document) => format!("read {}", crate::documents::written(document)),
        Restored::Unreadable(problem) => app_state::notice::unreadable(T::NAME, problem),
    }
}

fn left(folder: &Path) -> String {
    let mut names: Vec<String> = std::fs::read_dir(folder).map(|found| found.map(|entry| entry.unwrap()).map(|entry| format!("{} {}", entry.file_name().to_string_lossy(), if entry.path().is_dir() { "folder".to_owned() } else { entry.metadata().unwrap().len().to_string() })).collect()).unwrap_or_default();
    names.sort();
    names.join(", ")
}

fn save<T: Document>(published: &Published, path: &Path, document: &T) -> String {
    match app_details::io::write(published, path, &Stored(document.clone()), &never()) {
        Ok(warning) => format!("saved {}", j(&warning)),
        Err(why) => format!("not saved, {}", if why.contains("Couldn’t save the ") { why.split("Couldn’t save the ").nth(1).unwrap().split([':', '.']).next().unwrap().to_owned() } else { why }),
    }
}

fn each<T: Document>(from: &Path, prefix: &str, file: &str, to: &Path, sheet: &mut Sheet) {
    let published = Published::default();
    let mut held: Option<T> = None;
    for (at, path) in crate::documents::files(from, prefix).iter().enumerate().filter(|(at, _)| at % 5 == 0) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        sheet.tell(&format!("disk {name} loaded"), &told(&load::<T>(path)));
        let Restored::Read(document) = load::<T>(path) else { continue };
        let target = to.join(format!("{prefix}{}", at / 5 % 3)).join(file);
        let before = std::fs::read(&target).ok();
        let answer = save(&published, &target, &document);
        sheet.tell(&format!("disk {name} saved"), &format!("{answer} over {} left {} bytes {}", before.map_or(0, |bytes| bytes.len()), left(target.parent().unwrap()), String::from_utf8(std::fs::read(&target).unwrap()).unwrap()));
        held = Some(document);
    }
    let document = held.unwrap();
    sheet.tell(&format!("disk {prefix}missing"), &told(&load::<T>(&to.join("nowhere").join(file))));
    let blocked = to.join(format!("{prefix}file"));
    std::fs::write(&blocked, b"x").unwrap();
    sheet.tell(&format!("disk {prefix}below a file"), &format!("{} left {}", save(&published, &blocked.join(file), &document), std::fs::read_to_string(&blocked).unwrap()));
    let guarded = to.join(format!("{prefix}game"));
    std::fs::create_dir_all(&guarded).unwrap();
    published.set(Protection { folders: vec![guarded.clone()], ..Protection::default() });
    sheet.tell(&format!("disk {prefix}guarded"), &format!("{} left {}", save(&published, &guarded.join("deep").join(file), &document), left(&guarded)));
    let over = to.join(format!("{prefix}folder"));
    std::fs::create_dir_all(over.join(file)).unwrap();
    sheet.tell(&format!("disk {prefix}over a folder"), &format!("{} left {}", save(&Published::default(), &over.join(file), &document), left(&over)));
    let loaded = load::<T>(&over.join(file));
    sheet.tell(&format!("disk {prefix}a folder"), &told(&loaded));
}

pub fn answer(from: &Path, to: &Path, sheet: &mut Sheet) {
    std::fs::create_dir_all(to).unwrap();
    each::<Settings>(from, "settings-", "settings.json", to, sheet);
    each::<CampaignNotes>(from, "notes-", "campaign-notes.json", to, sheet);
    each::<app_state::layout::PagesDocument>(from, "pages-", "pages.json", to, sheet);
}
