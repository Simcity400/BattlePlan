use std::collections::BTreeSet;

use app_state::compare::Alignment;
use app_state::layout::{Catalogue, Cell, OptionValue, PagesDocument, Placement, PlacementId, PresetId, Share, ViewRef};
use app_state::pages::Pages;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::random::Random;

include!(concat!(env!("OUT_DIR"), "/old.rs"));

const COLUMNS: u32 = 12;

fn cell(x: u32, y: u16, w: u32, h: u16) -> Cell {
    Cell { x: Share::new(x, COLUMNS), y, w: Share::new(w, COLUMNS), h }
}

fn first_overview(catalogue: &Catalogue) -> Vec<Placement> {
    let widget = |(at, &(kind, view, x, y, w, h)): (usize, &(&str, &str, u32, u16, u32, u16))| {
        let mut own = catalogue.placement(&ViewRef { kind: kind.into(), view: view.into() }, PlacementId(at as u32 + 1), Some(cell(x, y, w, h))).unwrap();
        let gone: &[&str] = match kind {
            "event-feed" => &["oneCountry", "country"],
            "naval-battles" => &["sort", "reversed"],
            _ => &[],
        };
        gone.iter().for_each(|name| drop(own.options.remove(*name)));
        if kind == "navy-size" {
            own.options.insert("measure".into(), OptionValue::Choice("ships".into()));
        }
        own
    };
    FIRST.iter().enumerate().map(widget).collect()
}

fn two_columns(catalogue: &Catalogue, page: &str, rows: &[(&str, &str, u16, u16, u32)]) -> Vec<Placement> {
    let today = &catalogue.pages.iter().find(|default| default.id.0 == page).unwrap().placements;
    let widget = |at: usize| {
        let (left, right, y, h, split) = rows[at / 2];
        let (kind, place) = if at % 2 == 0 { (left, cell(0, y, split, h)) } else { (right, cell(split, y, COLUMNS - split, h)) };
        let view = match kind {
            "military-factory-spending" => Some("ring"),
            "equipment-stockpile" => Some("bars"),
            _ => None,
        };
        let mut own = today.iter().find(|placement| placement.view.kind == kind && view.is_none_or(|view| placement.view.view == view)).unwrap_or_else(|| panic!("{page} has no {kind}")).clone();
        own.id = PlacementId(at as u32 + 1);
        own.cell = place;
        match kind {
            "trade-flows" => drop(own.options.remove("top")),
            "equipment-losses" => drop(own.options.insert("count".into(), OptionValue::Choice("units".into()))),
            _ => {}
        }
        if own.view.view == "ring" {
            own.options.insert("showLegend".into(), OptionValue::Toggle(true));
        }
        own
    };
    (0..rows.len() * 2 - 1).map(widget).collect()
}

fn of_version(document: &PagesDocument, version: u32) -> PagesDocument {
    let mut value = json!(document);
    value["defaults_version"] = json!(version);
    serde_json::from_value(value).unwrap()
}

fn widgets<'a>(document: &'a mut PagesDocument, page: &str) -> &'a mut Vec<Placement> {
    &mut document.pages.iter_mut().find(|own| own.id.0 == page).unwrap().layout_mut().placements
}

fn three_columns(defaults: &PagesDocument, version: u32) -> PagesDocument {
    let order = [
        "scoreboard", "world-tension", "faction-strength", "territory", "factories", "army-size", "equipment-produced", "ships-produced", "trade-flows", "air-force-size", "navy-size",
        "lend-lease-balance", "casualties", "air-kills-losses", "casualties-between", "peace-deals", "territory-transfers", "game-score", "campaign-clock", "clock-changes", "eapm",
    ];
    let mut out = of_version(defaults, version);
    let mut tiles: Vec<Placement> = Vec::new();
    let mut y = 0;
    for (row, h) in order.chunks(3).zip([11, 11, 11, 11, 13, 11, 11]) {
        for (column, kind) in row.iter().enumerate() {
            let today = defaults.pages[0].layout().placements.iter().find(|placement| placement.view.kind == *kind).unwrap();
            let mut own = Placement { id: PlacementId(tiles.len() as u32 + 1), cell: Cell { x: Share::new(column as u32, 3), y, w: Share::new(1, 3), h }, ..today.clone() };
            if *kind == "trade-flows" {
                own.options.remove("top");
            }
            tiles.push(own);
        }
        y += h;
    }
    if version == 2 {
        tiles.truncate(18);
        tiles[17] = place_view("eapm", "players", 18, tiles[17].cell);
    }
    out.pages[0].layout_mut().placements = tiles;
    out
}

fn later_politics(defaults: &PagesDocument) -> PagesDocument {
    let mut out = of_version(defaults, 12);
    let tiles = widgets(&mut out, "politics");
    tiles[11] = place_view("balance-of-power", "default", 12, tiles[11].cell);
    tiles[14] = place_view("autonomy", "meters", 15, tiles[14].cell);
    out
}

fn diplomacy(defaults: &PagesDocument, version: u32, filtered: bool) -> PagesDocument {
    let mut out = of_version(defaults, version);
    let tiles = widgets(&mut out, "diplomacy");
    restore_tile_order(&mut tiles[6..15], &["war-goals", "war-contribution", "diplomatic-pacts", "peace-deals", "territory-transfers", "who-spies-on-whom", "volunteers", "lend-lease-balance", "trade-flows"]);
    if !filtered {
        ["oneCountry", "country"].iter().for_each(|name| drop(tiles[5].options.remove(*name)));
    }
    out
}

fn intelligence(defaults: &PagesDocument, version: u32, filtered: bool) -> PagesDocument {
    let mut out = of_version(defaults, version);
    let tiles = widgets(&mut out, "intelligence");
    restore_tile_order(tiles, &[
        "agency-comparison", "who-spies-on-whom", "intel-network-coverage", "agency-upgrades", "decryption", "operatives-roster", "espionage-log", "raid-tally", "raid-log",
        "diplomatic-relations", "diplomatic-pacts", "war-goals", "occupied-states", "occupation-trend", "governments-in-exile",
    ]);
    let mut y = 0;
    for (row, h) in tiles.chunks_mut(3).zip([13, 13, 11, 13, 11]) {
        for tile in row {
            tile.cell.y = y;
            tile.cell.h = h;
        }
        y += h;
    }
    for at in [1, 4, 6, 8, 12] {
        let view = if matches!(at, 1 | 4) { "matrix" } else { "default" };
        tiles[at] = place_view(&tiles[at].view.kind.clone(), view, tiles[at].id.0, tiles[at].cell);
    }
    tiles[6].preset = Some(PresetId("espionage-log:role=owner".into()));
    tiles[13].preset = None;
    if !filtered {
        ["oneCountry", "country"].iter().for_each(|name| drop(tiles[12].options.remove(*name)));
    }
    out
}

fn research(defaults: &PagesDocument) -> PagesDocument {
    let mut out = previous_army_defaults(defaults, 15);
    let tiles = widgets(&mut out, "research");
    restore_category_timeline(&mut tiles[1]);
    tiles[9] = place_view("faction-pooled-strength", "research", 10, tiles[9].cell);
    for (at, (kind, view)) in [("special-projects", "history"), ("decryption", "ciphers"), ("nuclear-arsenal", "lines")].into_iter().enumerate() {
        let above = tiles[9 + at].cell;
        tiles.push(place_view(kind, view, 13 + at as u32, Cell { y: above.y + above.h, ..above }));
    }
    out
}

fn first_economy(document: &mut PagesDocument) {
    let economy = widgets(document, "economy");
    for (at, kind, view) in [(1, "production-lines", "default"), (2, "equipment-stockpile", "time"), (4, "construction-spending", "ring"), (6, "equipment-produced", "country")] {
        economy[at] = place_view(kind, view, economy[at].id.0, economy[at].cell);
    }
}

fn with_legends(defaults: &PagesDocument) -> PagesDocument {
    let mut out = previous_loss_defaults(defaults, 5);
    restore_air_order(&mut out, 5);
    restore_navy_order(&mut out);
    *widgets(&mut out, "politics") = previous_politics();
    first_economy(&mut out);
    for page in &mut out.pages {
        let country = page.id.0 == "country-overview";
        for ring in page.layout_mut().placements.iter_mut().filter(|placement| placement.view.view == "ring") {
            let direct = country && matches!(ring.view.kind.as_str(), "military-factory-spending" | "dockyard-spending");
            ring.options.insert("showLegend".into(), OptionValue::Toggle(!direct));
        }
    }
    out
}

fn first_country(defaults: &PagesDocument) -> PagesDocument {
    let order = [
        "equipment-produced", "military-factory-spending", "equipment-stockpile", "factories", "construction-spending", "resource-balance", "ships-produced", "dockyard-spending", "fuel-branches",
        "army-losses-by-month", "equipment-losses", "casualties-between", "national-focus", "political-power-spending-breakdown", "ruling-party", "research", "doctrine-mastery", "idea-timeline",
        "event-choices", "spirit-history", "bombing-damage-breakdown",
    ];
    let mut out = previous_loss_defaults(defaults, 4);
    let tiles = widgets(&mut out, "country-overview");
    let current = tiles.clone();
    for (slot, kind) in tiles.iter_mut().zip(order) {
        *slot = Placement { id: slot.id, cell: slot.cell, ..current.iter().find(|placement| placement.view.kind == kind).unwrap().clone() };
        if slot.view.view == "ring" {
            slot.options.insert("showLegend".into(), OptionValue::Toggle(true));
        }
        match kind {
            "research" => drop(slot.options.insert("byCategory".into(), OptionValue::Toggle(false))),
            "army-losses-by-month" => drop(slot.options.insert("columns".into(), OptionValue::Choice("year".into()))),
            _ => {}
        }
    }
    out
}

fn alone(document: &PagesDocument, page: &str, version: u32, placements: Vec<Placement>) -> PagesDocument {
    let mut out = of_version(document, version);
    out.pages.retain(|own| own.id.0 == page);
    out.shown = out.pages[0].id.clone();
    out.pages[0].layout_mut().placements = placements;
    out
}

pub fn documents(catalogue: &Catalogue) -> Vec<(String, PagesDocument)> {
    let defaults = catalogue.document();
    let mut out = vec![
        ("0 overview".to_owned(), alone(&defaults, "overview", 0, first_overview(catalogue))),
        ("1 overview".to_owned(), alone(&defaults, "overview", 1, two_columns(catalogue, "overview", OVERVIEW))),
        ("1 country".to_owned(), alone(&defaults, "country-overview", 1, two_columns(catalogue, "country-overview", COUNTRY))),
        ("2 overview".to_owned(), three_columns(&defaults, 2)),
        ("3 overview".to_owned(), three_columns(&defaults, 3)),
        ("4 country".to_owned(), first_country(&defaults)),
        ("5 all".to_owned(), with_legends(&defaults)),
        ("12 politics".to_owned(), later_politics(&defaults)),
        ("15 research".to_owned(), research(&defaults)),
        ("22 occupation".to_owned(), of_version(&defaults, 22)),
    ];
    restore_occupation_layout(&mut out.last_mut().unwrap().1);
    for version in [6, 7, 8, 9] {
        out.push((format!("{version} losses"), previous_loss_defaults(&defaults, version)));
    }
    for version in [15, 16, 17, 18] {
        out.push((format!("{version} army"), previous_army_defaults(&defaults, version)));
    }
    for (version, filtered) in [(4, false), (13, true), (13, false)] {
        out.push((format!("{version} diplomacy {filtered}"), diplomacy(&defaults, version, filtered)));
    }
    for (version, filtered) in [(4, false), (23, true), (23, false)] {
        out.push((format!("{version} intelligence {filtered}"), intelligence(&defaults, version, filtered)));
    }
    for version in [19, 20] {
        let mut air = of_version(&defaults, version);
        restore_air_order(&mut air, version);
        out.push((format!("{version} air"), air));
    }
    for version in [4, 21] {
        let mut navy = of_version(&defaults, version);
        restore_navy_order(&mut navy);
        if version == 4 {
            let tiles = widgets(&mut navy, "navy");
            tiles.iter_mut().filter(|tile| tile.view.view == "ring").for_each(|ring| drop(ring.options.insert("showLegend".into(), OptionValue::Toggle(true))));
            let battles = tiles.iter_mut().find(|tile| tile.view.kind == "naval-battles").unwrap();
            ["sort", "reversed"].iter().for_each(|name| drop(battles.options.remove(*name)));
            tiles.iter_mut().filter(|tile| tile.view.kind == "equipment-losses").for_each(|losses| drop(losses.options.insert("count".into(), OptionValue::Choice("units".into()))));
        }
        out.push((format!("{version} navy"), navy));
    }
    let mut economy = of_version(&defaults, 6);
    first_economy(&mut economy);
    out.push(("6 economy".to_owned(), economy));
    out
}

pub fn known(catalogue: &Catalogue, old: &[(String, PagesDocument)]) -> Vec<Value> {
    let today = catalogue.document();
    let (mut met, mut pages) = (BTreeSet::new(), Vec::new());
    for (name, document) in old {
        let opened = Pages::new(catalogue.clone(), Some(document.clone())).document().clone();
        let version = json!(document)["defaults_version"].as_u64().unwrap();
        let mut taken = 0;
        for page in &document.pages {
            let own = today.pages.iter().find(|own| own.id == page.id).unwrap();
            let after = opened.pages.iter().find(|after| after.id == page.id).unwrap();
            if page.layout().placements == own.layout().placements || after.layout().placements != own.layout().placements {
                continue;
            }
            taken += 1;
            let digest: String = Sha256::digest(serde_json::to_vec(&page.layout().placements).unwrap()).iter().map(|byte| format!("{byte:02x}")).collect();
            if version < 2 || (HASHES.contains(&digest.as_str()) && met.insert(digest)) {
                pages.push(json!({ "version": version, "page": page.id, "placements": page.layout().placements }));
            }
        }
        assert!(taken > 0, "the app takes no page of {name} for one that it came with");
    }
    let missing: Vec<&&str> = HASHES.iter().filter(|hash| !met.contains(**hash)).collect();
    println!("{} old documents, {} of the {} hashes reached, not reached {missing:?}", old.len(), met.len(), HASHES.len());
    pages
}

pub fn near_misses(rng: &Random, document: &PagesDocument) -> Vec<PagesDocument> {
    let mut out = Vec::new();
    let change = |out: &mut Vec<PagesDocument>, what: &dyn Fn(&mut PagesDocument)| {
        let mut next = document.clone();
        what(&mut next);
        out.push(next);
    };
    let page = rng.below(document.pages.len() as u64) as usize;
    let count = document.pages[page].layout().placements.len() as u64;
    let widget = rng.below(count.max(1)) as usize;
    change(&mut out, &|next| if count > 0 { next.pages[page].layout_mut().placements[widget].zoom = 110 });
    change(&mut out, &|next| if count > 0 { next.pages[page].layout_mut().placements[widget].cell.h += 1 });
    change(&mut out, &|next| if count > 0 { next.pages[page].layout_mut().placements.truncate(widget) });
    change(&mut out, &|next| {
        if count > 0 {
            let options = &mut next.pages[page].layout_mut().placements[widget].options;
            let names: Vec<String> = options.keys().cloned().collect();
            if !names.is_empty() {
                options.remove(rng.pick(&names));
            }
        }
    });
    change(&mut out, &|next| next.pages[page].label = Some((*rng.pick(&["Mine", "country OVERVIEW", "Overview"])).to_owned()));
    change(&mut out, &|next| next.pages[page].layouts[0].name = Some((*rng.pick(&["Default", "Mine"])).to_owned()));
    change(&mut out, &|next| next.pages[page].layouts[0].alignment = Alignment::Anchors([(app_state::session::Role(0), 5)].into()));
    let version = json!(document)["defaults_version"].as_u64().unwrap() as u32;
    for other in [version.saturating_sub(1), version + 1, *rng.pick(&[0, 1, 2, 3, 23])] {
        out.push(of_version(document, other));
    }
    out
}

pub fn rich() -> Value {
    let widget = json!({
        "id": 7, "view": { "kind": "wars", "view": "gantt" },
        "options": { "a": { "Choice": "c" }, "b": { "Count": null }, "c": { "Number": -5 }, "d": "NoCountry", "e": { "Rows": ["x"] }, "f": { "Text": "t \u{fc}\"\n" }, "g": { "Country": "GER" }, "h": { "Row": null }, "i": { "Countries": ["GER"] }, "j": { "Toggle": true }, "k": { "Count": 7 }, "l": { "Country": null } },
        "aside": { "z": { "Toggle": false } }, "cell": { "x": "1/3", "y": 2, "w": "1/2", "h": 5 }, "title": "Wars", "preset": "p", "zoom": 100, "countries": { "Group": { "Top": 5 } }, "time": { "Range": { "from": 1, "to": 9 } }, "reads": { "Role": 1 },
        "table": { "height": "Compact", "bars": "Every", "rank": true, "sort": { "column": "c", "descending": true }, "order": ["b"], "columns": { "a": { "shown": true, "names": false, "width": 90 } } },
        "root": ["r:x"], "folded": ["y"], "stack": [{ "view": "gantt", "weight": 400 }, { "view": "b", "weight": 600 }],
    });
    let other = |id: u32, countries: Value, time: Value, reads: Value| json!({ "id": id, "view": { "kind": "map", "view": "default" }, "options": {}, "cell": { "x": "0", "y": 9, "w": "1", "h": 4 }, "zoom": 50, "countries": countries, "time": time, "reads": reads });
    let all = json!([widget, other(8, json!({ "Ever": { "Faction": "axis" } }), json!({ "Pin": -7 }), json!("Shown")), other(9, json!({ "Group": "Humans" }), json!("Campaign"), json!("Shown")), other(10, json!({ "Ever": { "War": "w" } }), json!("Follow"), json!({ "Role": 0 })), other(11, json!("All"), json!("Follow"), json!("Shown"))]);
    json!(serde_json::from_value::<Vec<Placement>>(all).unwrap())
}

pub fn many_layouts() -> Value {
    let rich = rich();
    json!({ "version": 3, "document": {
        "pages": [
            { "id": "own", "label": "Mine", "layouts": [
                { "id": 1, "name": "One", "placements": [rich[0]], "alignment": { "Anchors": { "0": 5, "1": 0, "65535": 4_294_967_295_u32 } } },
                { "id": 2, "placements": rich },
                { "id": 3, "name": "Three", "placements": [rich[1], rich[2]], "alignment": { "Anchors": {} } }
            ], "current": 2 },
            { "id": "b", "layouts": [{ "id": 4, "placements": [] }, { "id": 9, "name": "Second", "placements": [rich[3]], "alignment": { "Anchors": { "2": 700 } } }], "current": 9 }
        ], "shown": "b", "defaults_version": 24 } })
}
