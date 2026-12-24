use app_state::layout::{Catalogue, Is, OptionEntry, OptionKind, Unset};
use serde_json::{Value, json};

fn unset(unset: &Unset) -> &'static str {
    match unset {
        Unset::Follow => "Follow",
        Unset::Choose => "Choose",
        Unset::Every => "Every",
    }
}

fn option(option: &OptionEntry) -> Value {
    let kind = match &option.kind {
        OptionKind::Choice { choices, default } => json!({ "Choice": { "choices": choices, "default": default } }),
        OptionKind::Toggle { default } => json!({ "Toggle": { "default": default } }),
        OptionKind::Count { min, max, default } => json!({ "Count": { "min": min, "max": max, "default": default } }),
        OptionKind::Number { min, max } => json!({ "Number": { "min": min, "max": max } }),
        OptionKind::Country => json!("Country"),
        OptionKind::Countries => json!("Countries"),
        OptionKind::Row { unset: held } => json!({ "Row": { "unset": unset(held) } }),
        OptionKind::Rows { unset: held } => json!({ "Rows": { "unset": unset(held) } }),
        OptionKind::Keys => json!("Keys"),
        OptionKind::Text { max } => json!({ "Text": { "max": max } }),
    };
    let when = option.when.as_ref().map(|when| {
        let is = match &when.is {
            Is::Choices(choices) => json!({ "Choices": choices }),
            Is::Toggle(on) => json!({ "Toggle": on }),
        };
        json!({ "option": when.option, "is": is })
    });
    json!({ "name": option.name, "label": option.label, "kind": kind, "single_country": option.single_country, "when": when })
}

pub fn text(catalogue: &Catalogue) -> String {
    let views: Vec<Value> = catalogue
        .views
        .iter()
        .map(|entry| {
            let times: Vec<String> = entry.times.iter().map(|time| format!("{time:?}")).collect();
            json!({
                "view": entry.view, "title": entry.title, "category": entry.category, "least_rows": entry.least_rows, "w": entry.size.w, "h": entry.size.h,
                "options": entry.options.iter().map(option).collect::<Vec<_>>(), "times": times, "totals": entry.totals, "map": entry.map,
            })
        })
        .collect();
    let pages: Vec<Value> = catalogue.pages.iter().map(|page| json!({ "id": page.id, "label": page.label, "placements": page.placements })).collect();
    json!({ "views": views, "presets": catalogue.presets, "pages": pages }).to_string()
}
