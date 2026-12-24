use std::path::{Path, PathBuf};

use app_state::document::{Document, Stored};
use app_state::layout::PagesDocument;
use app_state::notice::{Restored, Version, restore};
use app_state::pages::Pages;
use app_state::session::CampaignNotes;
use app_state::settings::Settings;

pub fn files(folder: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.file_name().unwrap().to_string_lossy().starts_with(prefix)).collect();
    found.sort();
    found
}

pub fn restored<T: Document>(bytes: &[u8]) -> Restored<T> {
    app_state::notice::restored(serde_json::from_slice::<Version>(bytes).map_err(|error| error.to_string()), || T::read(bytes).map_err(|error| error.to_string()))
}

pub fn written<T: Document>(document: &T) -> String {
    let mut out = Vec::new();
    T::write(&Stored(document.clone()), &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn one<T: Document>(folder: &Path, prefix: &str, sheet: &mut crate::Sheet, after: impl Fn(Option<T>) -> String) {
    for path in files(folder, prefix) {
        let bytes = std::fs::read(&path).unwrap();
        let mut notices = Vec::new();
        let document = restore(restored::<T>(&bytes), &mut notices);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let saved = document.as_ref().map_or_else(|| serde_json::to_string(&notices).unwrap(), written);
        sheet.tell(&format!("document {name}"), &saved);
        let next = after(document);
        if !next.is_empty() {
            sheet.tell(&format!("document {name} opened"), &next);
        }
    }
}

pub fn answer(folder: &Path, sheet: &mut crate::Sheet) {
    let catalogue = app_base::catalogue::build();
    one::<Settings>(folder, "settings-", sheet, |_| String::new());
    one::<CampaignNotes>(folder, "notes-", sheet, |_| String::new());
    one::<PagesDocument>(folder, "pages-", sheet, |saved| written(Pages::new(catalogue.clone(), saved).document()));
}
