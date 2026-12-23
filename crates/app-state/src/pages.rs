use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::layout::{self, Catalogue, Cell, Change, Layout, LayoutId, OptionValue, PageId, PagesDocument, Placement, PlacementId, PresetEntry, PresetId, ViewRef};
use crate::machine::{Event, Ignored, Machine, Outcome, Refusal, Token};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Panel {
    Closed,
    Picker { query: String, chosen: Option<ViewRef> },
    ConfirmDiscard,
    ConfirmReset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Viewing,
    Editing { draft: Vec<Placement>, panel: Panel },
}

static VIEWING: Edit = Edit::Viewing;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageTask {
    Idle,
    Renaming { page: PageId, label: String },
    Deleting { page: PageId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shift {
    Up,
    Down,
    To(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaveAs {
    Update,
    New,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PagesEvent {
    Show(PageId),
    AddPage,
    BeginRename(PageId),
    MovePage(PageId, Shift),
    DeletePage(PageId),
    ResetPages,
    ResetOverrides(crate::widget_defaults::Key),
    Edit,
    Undo,
    Redo,
    Done,
    Discard,
    Reset,
    Confirm,
    Back,
    Picker,
    Query(String),
    Pick(ViewRef),
    Add(ViewRef),
    Move(PlacementId, crate::layout::Share, u16),
    Resize(PlacementId, crate::layout::Share, u16),
    Remove(PlacementId),
    Name(String),
    Save(SaveAs),
    #[serde(skip)]
    Change(PlacementId, Change),
    AddRooted { source: PlacementId, root: Vec<String> },
    #[serde(skip)]
    AddDrawn(Box<Placement>),
    Collect { source: PlacementId, kind: String, option: String, key: String },
    #[serde(skip)]
    CommitAll,
    AddPreset(PresetId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PagesEffect {
    Save(PagesDocument),
}

impl Event for PagesEvent {}

pub(crate) const KEEP_A_PAGE: &str = "Keep at least one page";
pub const NO_PAGE: &str = "That page no longer exists.";
pub(crate) const NO_WIDGET: &str = "That widget is no longer on this layout.";

#[derive(Clone, Debug, Default, PartialEq)]
struct History {
    undo: Vec<Vec<Placement>>,
    redo: Vec<Vec<Placement>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pages {
    doc: PagesDocument,
    edits: BTreeMap<PageId, Edit>,
    history: BTreeMap<PageId, History>,
    eras: BTreeMap<PageId, u32>,
    task: PageTask,
    catalogue: Catalogue,
    static_presets: usize,
}

fn split_equipment_losses(placement: &mut Placement) {
    let scope = match placement.options.get("scope") {
        Some(OptionValue::Choice(scope)) => scope.as_str(),
        _ => "all",
    };
    let dockyards_only = scope == "all" && placement.view.view == "mosaic" && placement.root.is_empty()
        && !matches!(placement.options.get("splitBy"), Some(OptionValue::Choice(split)) if split == "cause")
        && matches!(placement.options.get("hidden"), Some(OptionValue::Rows(keys))
            if keys.iter().any(|k| k == "Military Factories") && !keys.iter().any(|k| k == "Dockyards"));
    let naval = scope == "naval" || dockyards_only
        || placement.root.first().is_some_and(|step| {
            matches!(step.as_str(), "r:Dockyards" | "r:sunk-ships" | "r:sunk-convoys")
                || step.starts_with("r:Dockyards\u{1f}")
        });
    if naval {
        placement.view.kind = "naval-equipment-losses".to_owned();
    }
    for options in [&mut placement.options, &mut placement.aside] {
        if naval {
            options.remove("scope");
            options.remove("land-source");
        }
        if let Some(OptionValue::Rows(keys)) = options.get_mut("hidden") {
            keys.retain(|key| !matches!(key.as_str(), "Military Factories" | "Dockyards"));
        }
    }
    placement.root.retain(|step| !matches!(step.as_str(),
        "r:Dockyards" | "r:Military Factories" | "n:Dockyard IC Lost" | "n:Military Factory IC Lost"
    ));
}

impl Pages {
    pub fn new(catalogue: Catalogue, saved: Option<PagesDocument>) -> Self {
        let mut document = saved.filter(|doc| crate::document::Document::check(doc).is_ok()).unwrap_or_else(|| catalogue.document());
        catalogue.own_names(&mut document);
        catalogue.update_defaults(&mut document);
        let placements = document.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
        for placement in placements {
            if placement.view.kind == "navy-size" {
                placement.options.remove("measure");
                placement.aside.remove("measure");
            }
            if placement.view.kind == "equipment-losses" {
                split_equipment_losses(placement);
            }
            if placement.view.kind == "military-factory-spending"
                && let Some(chosen) = placement.options.remove("equipment")
            {
                placement.options.entry("scope".to_owned()).or_insert(chosen);
            }
            for (name, value) in placement.options.iter_mut().chain(&mut placement.aside) {
                if matches!(name.as_str(), "decimals" | "icDecimals" | "fuelDecimals" | "digits") && matches!(value, OptionValue::Count(Some(3..=5))) {
                    *value = OptionValue::Count(Some(2));
                }
            }
        }
        let static_presets = catalogue.presets.len();
        Pages { doc: document, edits: BTreeMap::new(), history: BTreeMap::new(), eras: BTreeMap::new(), task: PageTask::Idle, catalogue, static_presets }
    }

    pub fn document(&self) -> &PagesDocument {
        &self.doc
    }

    pub fn at_defaults(&self) -> bool {
        self.edits.keys().all(|page| !self.dirty(page)) && self.doc.pages == self.catalogue.document().pages
    }

    pub fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }

    pub(crate) fn follow_widgets(&mut self, widgets: &crate::widget_defaults::WidgetDefaults) -> bool {
        if self.catalogue.widgets == *widgets {
            return false;
        }
        self.catalogue.widgets = widgets.clone();
        true
    }

    pub fn overriding(&self, key: crate::widget_defaults::Key) -> Vec<layout::Overriding> {
        let mut out = self.catalogue.overriding(&self.doc, key);
        for (page, edit) in &self.edits {
            let Edit::Editing { draft, .. } = edit else { continue };
            let Some(saved) = self.doc.page(page) else { continue };
            let current = saved.current;
            out.retain(|held| !(held.page == *page && held.layout == current));
            let layout = Layout { id: current, name: None, placements: draft.clone(), alignment: crate::compare::Alignment::Calendar };
            let drafted = PagesDocument { pages: vec![layout::Page { id: page.clone(), label: saved.label.clone(), layouts: vec![layout], current }], shown: page.clone(), defaults_version: self.doc.defaults_version };
            out.extend(self.catalogue.overriding(&drafted, key));
        }
        out
    }

    pub fn set_recording_presets(&mut self, presets: Vec<PresetEntry>) -> bool {
        if self.catalogue.presets[self.static_presets..] == presets[..] {
            return false;
        }
        self.catalogue.presets.truncate(self.static_presets);
        self.catalogue.presets.extend(presets);
        true
    }

    pub fn shown(&self) -> &PageId {
        &self.document().shown
    }

    pub fn place(&self) -> crate::frame::Place {
        let page = self.shown().clone();
        let era = self.eras.get(&page).copied().unwrap_or(0);
        crate::frame::Place { layout: self.document().shown().current, era, page }
    }

    fn new_era(&mut self, pages: Vec<PageId>) {
        for page in pages {
            *self.eras.entry(page).or_default() += 1;
        }
    }

    pub fn task(&self) -> &PageTask {
        &self.task
    }

    pub fn edit(&self, page: &PageId) -> &Edit {
        self.edits.get(page).unwrap_or(&VIEWING)
    }

    pub fn placements(&self) -> &[Placement] {
        match self.edit(self.shown()) {
            Edit::Editing { draft, .. } => draft,
            Edit::Viewing => &self.document().shown().layout().placements,
        }
    }

    pub fn placements_of(&self, page: &PageId) -> Option<&[Placement]> {
        match self.edit(page) {
            Edit::Editing { draft, .. } => Some(draft),
            Edit::Viewing => self.document().page(page).map(|page| page.layout().placements.as_slice()),
        }
    }

    pub fn placement(&self, id: PlacementId) -> Option<&Placement> {
        self.placements().iter().find(|placement| placement.id == id)
    }

    pub fn dirty(&self, page: &PageId) -> bool {
        match (self.edit(page), self.document().page(page)) {
            (Edit::Editing { draft, .. }, Some(saved)) => *draft != saved.layout().placements,
            _ => false,
        }
    }

    pub fn unsaved(&self) -> Vec<(PageId, String)> {
        self.document().pages.iter().filter(|page| self.dirty(&page.id)).map(|page| (page.id.clone(), self.label(page).to_owned())).collect()
    }

    pub fn label<'a>(&'a self, page: &'a layout::Page) -> &'a str {
        self.catalogue.page_label(page)
    }

    pub fn title<'a>(&'a self, placement: &'a Placement) -> std::borrow::Cow<'a, str> {
        self.catalogue.title(placement)
    }

    pub fn check(&self, id: PlacementId, change: &Change) -> Result<(), Refusal> {
        let placement = self.placement(id).ok_or_else(|| Refusal::new(NO_WIDGET))?;
        self.catalogue.changed(placement, change.clone()).map(|_| ())
    }

    fn save(&mut self, document: PagesDocument) -> Outcome<PagesEffect> {
        if let Err(refusal) = crate::document::Document::check(&document) {
            return Outcome::Refused(refusal);
        }
        if document == self.doc {
            return Outcome::none();
        }
        self.doc = document.clone();
        Outcome::one(PagesEffect::Save(document))
    }

    fn edited(&mut self, document: PagesDocument, edits: BTreeMap<PageId, Edit>) -> Outcome<PagesEffect> {
        let outcome = self.save(document);
        if outcome.applied() {
            self.edits = edits;
        }
        outcome
    }

    fn set_edit(&mut self, edit: Edit) -> Outcome<PagesEffect> {
        let page = self.shown().clone();
        match edit {
            Edit::Viewing => self.edits.remove(&page),
            edit => self.edits.insert(page, edit),
        };
        Outcome::none()
    }

    fn draft_mut(&mut self) -> Option<(&mut Vec<Placement>, &mut Panel)> {
        let page = self.shown().clone();
        match self.edits.get_mut(&page) {
            Some(Edit::Editing { draft, panel }) => Some((draft, panel)),
            _ => None,
        }
    }

    pub fn fitted(&self, room: layout::Room) -> Cow<'_, [Placement]> {
        layout::fitted(self.placements(), room, |p| self.catalogue.least_rows(&p.view))
    }

    pub fn preview(&self, room: layout::Room, visible: &[Placement], id: PlacementId, cell: Cell) -> Option<Vec<Placement>> {
        let least = |p: &Placement| self.catalogue.least_rows(&p.view);
        let next = layout::arrange(self.placements(), visible, id, cell, least)?;
        Some(match layout::fitted(&next, room, least) {
            Cow::Borrowed(_) => next,
            Cow::Owned(wrapped) => wrapped,
        })
    }

    fn arranged(&mut self, room: Option<layout::Room>, id: PlacementId, target: impl FnOnce(Cell) -> Option<Cell>) -> Outcome<PagesEffect> {
        let Some(Edit::Editing { draft, panel: Panel::Closed }) = self.edits.get_mut(&self.doc.shown) else { return Outcome::Ignored(Ignored::NotNow) };
        let least = |p: &Placement| self.catalogue.least_rows(&p.view);
        let visible = room.map_or(Cow::Borrowed(draft.as_slice()), |room| layout::fitted(draft, room, least));
        let Some(placement) = visible.iter().find(|p| p.id == id) else { return Outcome::refuse(NO_WIDGET) };
        let next = match target(placement.cell) {
            None => layout::remove(draft.clone(), id),
            Some(to) => layout::arrange(draft, &visible, id, to, least),
        };
        let Some(next) = next else { return Outcome::Ignored(Ignored::Unchanged) };
        *draft = next;
        Outcome::none()
    }

    fn page_event(&mut self, event: PagesEvent) -> Outcome<PagesEffect> {
        let mut doc = self.document().clone();
        match event {
            PagesEvent::Show(page) => {
                if doc.page(&page).is_none() {
                    return Outcome::refuse(NO_PAGE);
                }
                if page == doc.shown {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let edits = self.edits.clone();
                doc.shown = page;
                self.edited(doc, edits)
            }
            PagesEvent::AddPage => {
                let edits = self.edits.clone();
                let page = doc.add_page();
                doc.shown = page.clone();
                let outcome = self.edited(doc, edits);
                if outcome.applied() {
                    self.task = PageTask::Renaming { label: self.catalogue.built_in_label(&page).to_owned(), page };
                }
                outcome
            }
            PagesEvent::BeginRename(page) => {
                let Some(entry) = doc.page(&page) else { return Outcome::refuse(NO_PAGE) };
                self.task = PageTask::Renaming { label: self.catalogue.page_label(entry).to_owned(), page };
                Outcome::none()
            }
            PagesEvent::MovePage(page, shift) => {
                let Some(at) = doc.pages.iter().position(|entry| entry.id == page) else { return Outcome::refuse(NO_PAGE) };
                let to = match shift {
                    Shift::Up => at.checked_sub(1),
                    Shift::Down => Some(at + 1).filter(|to| *to < doc.pages.len()),
                    Shift::To(to) => Some(to).filter(|to| *to < doc.pages.len() && *to != at),
                };
                let Some(to) = to else { return Outcome::Ignored(Ignored::NotNow) };
                let moved = doc.pages.remove(at);
                doc.pages.insert(to, moved);
                self.save(doc)
            }
            PagesEvent::DeletePage(page) => {
                if doc.page(&page).is_none() {
                    return Outcome::refuse(NO_PAGE);
                }
                if doc.pages.len() == 1 {
                    return Outcome::refuse(KEEP_A_PAGE);
                }
                self.task = PageTask::Deleting { page };
                Outcome::none()
            }
            PagesEvent::ResetOverrides(key) => {
                let mut edits = self.edits.clone();
                for edit in edits.values_mut() {
                    if let Edit::Editing { draft, .. } = edit {
                        *draft = draft.iter().map(|placement| self.catalogue.without_overrides(placement, key)).collect();
                    }
                }
                let placements = doc.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
                for placement in placements {
                    *placement = self.catalogue.without_overrides(placement, key);
                }
                if doc == self.doc && edits == self.edits {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.edits = edits;
                self.save(doc)
            }
            PagesEvent::ResetPages => {
                let fresh = self.catalogue.document();
                if fresh == doc && self.edits.is_empty() {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.edits.clear();
                self.doc = fresh.clone();
                Outcome::one(PagesEffect::Save(fresh))
            }
            _ => unreachable!("page_event takes only page events"),
        }
    }

    fn task_event(&mut self, event: PagesEvent) -> Outcome<PagesEffect> {
        let mut doc = self.document().clone();
        match (self.task.clone(), event) {
            (PageTask::Renaming { page, label }, PagesEvent::Name(next)) => {
                if label == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.task = PageTask::Renaming { page, label: next };
                Outcome::none()
            }
            (PageTask::Renaming { page, label }, PagesEvent::Confirm) => {
                self.task = PageTask::Idle;
                let label = (!label.trim().is_empty()).then(|| self.catalogue.own_label(&page, &label));
                match (doc.page_mut(&page), label) {
                    (Some(entry), Some(label)) if entry.label != label => {
                        entry.label = label;
                        self.save(doc)
                    }
                    _ => Outcome::none(),
                }
            }
            (PageTask::Deleting { page }, PagesEvent::Confirm) => {
                self.task = PageTask::Idle;
                let Some(at) = doc.pages.iter().position(|entry| entry.id == page) else { return Outcome::none() };
                let mut edits = self.edits.clone();
                edits.remove(&page);
                doc.pages.remove(at);
                if doc.shown == page {
                    doc.shown = doc.pages[at.min(doc.pages.len() - 1)].id.clone();
                }
                self.edited(doc, edits)
            }
            (_, PagesEvent::Back) => {
                self.task = PageTask::Idle;
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn added(&mut self, make: impl Fn(&[Placement]) -> Result<Placement, Refusal>) -> Outcome<PagesEffect> {
        let place = |placements: &[Placement]| make(placements).map(|placement| layout::add(placements.to_vec(), placement));
        if let Some((draft, _)) = self.draft_mut() {
            return match place(draft) {
                Err(refusal) => Outcome::Refused(refusal),
                Ok(next) => {
                    *draft = next;
                    Outcome::none()
                }
            };
        }
        let mut doc = self.document().clone();
        let layout = doc.page_mut(&doc.shown.clone()).expect("the shown page exists").layout_mut();
        match place(&layout.placements) {
            Err(refusal) => Outcome::Refused(refusal),
            Ok(next) => {
                layout.placements = next;
                self.save(doc)
            }
        }
    }

    fn added_view(&mut self, view: ViewRef) -> Outcome<PagesEffect> {
        let catalogue = self.catalogue.clone();
        self.added(|placements| catalogue.placement(&view, layout::fresh_placement(placements), None).ok_or_else(|| Refusal(layout::not_installed(&view.kind))))
    }

    fn added_preset(&mut self, id: PresetId) -> Outcome<PagesEffect> {
        let catalogue = self.catalogue.clone();
        self.added(|placements| catalogue.preset_placement(&id, layout::fresh_placement(placements), None).ok_or_else(|| Refusal(layout::unknown_preset(&id))))
    }

    fn added_rooted(&mut self, source: PlacementId, root: Vec<String>) -> Outcome<PagesEffect> {
        let catalogue = self.catalogue.clone();
        self.added(|placements| {
            let from = placements.iter().find(|placed| placed.id == source).ok_or_else(|| Refusal::new(NO_WIDGET))?;
            let cell = catalogue.default_cell(&from.view).unwrap_or(from.cell);
            Ok(Placement { id: layout::fresh_placement(placements), root: root.clone(), title: None, cell, ..from.clone() })
        })
    }

    fn added_drawn(&mut self, drawn: Placement) -> Outcome<PagesEffect> {
        let cell = self.catalogue.default_cell(&drawn.view).unwrap_or(drawn.cell);
        self.added(|placements| Ok(Placement { id: layout::fresh_placement(placements), cell, ..drawn.clone() }))
    }

    fn collected(&mut self, source: PlacementId, kind: &str, option: String, key: String) -> Outcome<PagesEffect> {
        let placements = self.placements().to_vec();
        let mut gathering: Vec<&Placement> = placements.iter().filter(|placed| placed.view.kind == kind).collect();
        gathering.sort_by_key(|placed| (placed.cell.y, placed.cell.x));
        if let Some(target) = gathering.first() {
            let mut keys = match target.options.get(&option) {
                Some(OptionValue::Rows(keys)) => keys.clone(),
                _ => Vec::new(),
            };
            match keys.iter().position(|held| *held == key) {
                Some(at) => {
                    keys.remove(at);
                }
                None => keys.push(key),
            }
            return self.changed(target.id, Change::Option(option, OptionValue::Rows(keys)));
        }
        let catalogue = self.catalogue.clone();
        let Some(view) = catalogue.views.iter().find(|entry| entry.view.kind == kind).map(|entry| entry.view.clone()) else {
            return Outcome::Refused(Refusal(layout::not_installed(kind)));
        };
        self.added_at(|placements| {
            let from = placements.iter().find(|placed| placed.id == source).ok_or_else(|| Refusal::new(NO_WIDGET))?;
            let mut placement = catalogue.placement(&view, layout::fresh_placement(placements), None).ok_or_else(|| Refusal(layout::not_installed(&view.kind)))?;
            placement.options.insert(option.clone(), OptionValue::Rows(vec![key.clone()]));
            Ok((placement, from.cell))
        })
    }

    fn added_at(&mut self, make: impl Fn(&[Placement]) -> Result<(Placement, Cell), Refusal>) -> Outcome<PagesEffect> {
        let place = |placements: &[Placement]| make(placements).map(|(placement, source)| layout::add_beside(placements.to_vec(), placement, source));
        if let Some((draft, _)) = self.draft_mut() {
            return match place(draft) {
                Err(refusal) => Outcome::Refused(refusal),
                Ok(next) => {
                    *draft = next;
                    Outcome::none()
                }
            };
        }
        let mut doc = self.document().clone();
        let layout = doc.page_mut(&doc.shown.clone()).expect("the shown page exists").layout_mut();
        match place(&layout.placements) {
            Err(refusal) => Outcome::Refused(refusal),
            Ok(next) => {
                layout.placements = next;
                self.save(doc)
            }
        }
    }

    fn saved_as(&mut self, how: SaveAs) -> Outcome<PagesEffect> {
        let page = self.shown().clone();
        let draft = match self.edits.get(&page) {
            Some(Edit::Editing { draft, panel: Panel::Closed }) => draft.clone(),
            _ => return Outcome::Ignored(Ignored::NotNow),
        };
        let mut doc = self.document().clone();
        let mut edits = self.edits.clone();
        edits.remove(&page);
        match how {
            SaveAs::Update => {
                doc.page_mut(&page).expect("the shown page exists").layout_mut().placements = draft;
                self.edited(doc, edits)
            }
            SaveAs::New => {
                let at = doc.pages.iter().position(|entry| entry.id == page).expect("the shown page exists");
                let alignment = doc.pages[at].layout().alignment.clone();
                let id = doc.fresh_page();
                let layout = Layout { id: LayoutId(1), name: None, placements: draft, alignment };
                doc.pages.insert(at + 1, layout::Page { id: id.clone(), label: None, layouts: vec![layout], current: LayoutId(1) });
                doc.shown = id.clone();
                let outcome = self.edited(doc, edits);
                if outcome.applied() {
                    self.task = PageTask::Renaming { label: self.catalogue.built_in_label(&id).to_owned(), page: id };
                }
                outcome
            }
        }
    }

    fn commit_all(&mut self) -> Outcome<PagesEffect> {
        let mut doc = self.doc.clone();
        for (page, edit) in &self.edits {
            if let (Edit::Editing { draft, .. }, Some(entry)) = (edit, doc.page_mut(page)) {
                entry.layout_mut().placements = draft.clone();
            }
        }
        if doc == self.doc && self.edits.is_empty() && self.task == PageTask::Idle {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        let outcome = self.edited(doc, BTreeMap::new());
        if outcome.applied() {
            self.task = PageTask::Idle;
        }
        outcome
    }

    fn changed(&mut self, id: PlacementId, change: Change) -> Outcome<PagesEffect> {
        let catalogue = self.catalogue.clone();
        let apply = |placements: &[Placement]| -> Result<Vec<Placement>, Refusal> {
            let placement = placements.iter().find(|placement| placement.id == id).ok_or_else(|| Refusal::new(NO_WIDGET))?;
            let next = catalogue.changed(placement, change)?;
            let placements = placements.iter().map(|placement| if placement.id == id { next.clone() } else { placement.clone() }).collect();
            Ok(layout::settle(placements, id))
        };
        if let Some((draft, _)) = self.draft_mut() {
            return match apply(draft) {
                Err(refusal) => Outcome::Refused(refusal),
                Ok(next) if next == *draft => Outcome::Ignored(Ignored::Unchanged),
                Ok(next) => {
                    *draft = next;
                    Outcome::none()
                }
            };
        }
        let mut doc = self.document().clone();
        let layout = doc.page_mut(&doc.shown.clone()).expect("the shown page exists").layout_mut();
        match apply(&layout.placements) {
            Err(refusal) => Outcome::Refused(refusal),
            Ok(next) if next == layout.placements => Outcome::Ignored(Ignored::Unchanged),
            Ok(next) => {
                layout.placements = next;
                self.save(doc)
            }
        }
    }
}

impl Machine for Pages {
    type Event = PagesEvent;
    type Effect = PagesEffect;

    fn step(&mut self, event: PagesEvent) -> Outcome<PagesEffect> {
        self.step_in(event, None)
    }

    fn kind(&self) -> &'static str {
        match self.task {
            PageTask::Renaming { .. } => return "renaming-page",
            PageTask::Deleting { .. } => return "confirming-delete",
            PageTask::Idle => {}
        }
        match self.edit(self.shown()) {
            Edit::Viewing => "viewing",
            Edit::Editing { panel: Panel::Closed, .. } => "editing",
            Edit::Editing { panel: Panel::Picker { .. }, .. } => "picking",
            Edit::Editing { panel: Panel::ConfirmDiscard, .. } => "confirming-discard",
            Edit::Editing { panel: Panel::ConfirmReset, .. } => "confirming-reset",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}

impl Pages {
    pub(crate) fn step_in(&mut self, event: PagesEvent, room: Option<layout::Room>) -> Outcome<PagesEffect> {
        let editing = self.edits.keys().cloned().collect::<std::collections::BTreeSet<_>>();
        let page = self.shown().clone();
        let reset = event == PagesEvent::ResetPages;
        let reset_overrides = matches!(event, PagesEvent::ResetOverrides(_));
        let remember = editing.contains(&page) && matches!(event,
            PagesEvent::Move(..) | PagesEvent::Resize(..) | PagesEvent::Remove(_) | PagesEvent::Change(..)
            | PagesEvent::Add(_) | PagesEvent::AddPreset(_) | PagesEvent::AddDrawn(_) | PagesEvent::AddRooted { .. }
            | PagesEvent::Collect { .. } | PagesEvent::Reset | PagesEvent::Confirm
        );
        let before = remember.then(|| self.placements().to_vec());
        let outcome = self.act(event, room);
        if outcome.applied() {
            let now: std::collections::BTreeSet<PageId> = self.edits.keys().cloned().collect();
            let rebuilt = if reset { self.doc.pages.iter().map(|page| page.id.clone()).collect() } else { editing.symmetric_difference(&now).cloned().collect() };
            self.new_era(rebuilt);
            self.history.retain(|id, _| !reset_overrides && now.contains(id));
            if let Some(before) = before && let Some(Edit::Editing { draft, .. }) = self.edits.get(&page) && before != *draft {
                let history = self.history.entry(page).or_default();
                history.undo.push(before);
                history.redo.clear();
            }
        }
        outcome
    }

    fn restore_draft(&mut self, redo: bool) -> Outcome<PagesEffect> {
        let page = self.shown().clone();
        let Some(Edit::Editing { draft, panel: Panel::Closed }) = self.edits.get_mut(&page) else { return Outcome::Ignored(Ignored::NotNow) };
        let Some(history) = self.history.get_mut(&page) else { return Outcome::Ignored(Ignored::Unchanged) };
        let (from, to) = if redo { (&mut history.redo, &mut history.undo) } else { (&mut history.undo, &mut history.redo) };
        let Some(previous) = from.pop() else { return Outcome::Ignored(Ignored::Unchanged) };
        to.push(std::mem::replace(draft, previous));
        self.new_era(vec![page]);
        Outcome::none()
    }

    fn act(&mut self, event: PagesEvent, room: Option<layout::Room>) -> Outcome<PagesEffect> {
        let page = self.shown().clone();
        let saved = self.document().shown().layout().placements.clone();
        let dirty = self.dirty(&page);
        let edit = self.edit(&page).clone();
        let panel_open = matches!(&edit, Edit::Editing { panel, .. } if *panel != Panel::Closed);
        if event == PagesEvent::CommitAll {
            return self.commit_all();
        }
        if self.task != PageTask::Idle {
            return self.task_event(event);
        }
        let structural = matches!(
            event,
            PagesEvent::Show(_)
                | PagesEvent::AddPage
                | PagesEvent::BeginRename(_)
                | PagesEvent::MovePage(..)
                | PagesEvent::DeletePage(_)
                | PagesEvent::ResetPages
                | PagesEvent::ResetOverrides(_)
                | PagesEvent::Change(..)
                | PagesEvent::AddRooted { .. }
        );
        if panel_open && structural {
            return Outcome::Ignored(Ignored::NotNow);
        }
        match (edit, event) {
            (_, event @ (PagesEvent::Show(_) | PagesEvent::AddPage | PagesEvent::BeginRename(_) | PagesEvent::MovePage(..) | PagesEvent::DeletePage(_) | PagesEvent::ResetPages | PagesEvent::ResetOverrides(_))) => self.page_event(event),
            (_, PagesEvent::AddRooted { source, root }) => self.added_rooted(source, root),
            (_, PagesEvent::Collect { source, kind, option, key }) => self.collected(source, &kind, option, key),
            (_, PagesEvent::Change(id, change)) => self.changed(id, change),
            (_, PagesEvent::Undo) => self.restore_draft(false),
            (_, PagesEvent::Redo) => self.restore_draft(true),
            (Edit::Viewing, PagesEvent::Edit) => self.set_edit(Edit::Editing { draft: saved, panel: Panel::Closed }),
            (Edit::Viewing, PagesEvent::Picker) => self.set_edit(Edit::Editing { draft: saved, panel: Panel::Picker { query: String::new(), chosen: None } }),
            (Edit::Editing { panel: Panel::Closed, .. }, PagesEvent::Done) if dirty => self.saved_as(SaveAs::Update),
            (Edit::Editing { panel: Panel::Closed, .. }, PagesEvent::Done) => self.set_edit(Edit::Viewing),
            (Edit::Editing { panel: Panel::Closed, .. }, PagesEvent::Save(how)) => self.saved_as(how),
            (Edit::Editing { draft, panel: Panel::Closed }, PagesEvent::Discard) if dirty => self.set_edit(Edit::Editing { draft, panel: Panel::ConfirmDiscard }),
            (Edit::Editing { panel: Panel::Closed, .. }, PagesEvent::Discard) => self.set_edit(Edit::Viewing),
            (Edit::Editing { draft, panel: Panel::Closed }, PagesEvent::Reset) if dirty => self.set_edit(Edit::Editing { draft, panel: Panel::ConfirmReset }),
            (Edit::Editing { panel: Panel::ConfirmDiscard, .. }, PagesEvent::Confirm) => self.set_edit(Edit::Viewing),
            (Edit::Editing { panel: Panel::Closed, .. }, PagesEvent::Reset) | (Edit::Editing { panel: Panel::ConfirmReset, .. }, PagesEvent::Confirm) => {
                let draft = self.catalogue.defaults(&page);
                self.new_era(vec![page]);
                self.set_edit(Edit::Editing { draft, panel: Panel::Closed })
            }
            (Edit::Editing { draft, panel }, PagesEvent::Back) if panel != Panel::Closed => self.set_edit(Edit::Editing { draft, panel: Panel::Closed }),
            (Edit::Editing { draft, panel: Panel::Closed }, PagesEvent::Picker) => self.set_edit(Edit::Editing { draft, panel: Panel::Picker { query: String::new(), chosen: None } }),
            (Edit::Editing { draft, panel: Panel::Picker { query, chosen } }, PagesEvent::Query(next)) => {
                if query == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let chosen = chosen.filter(|_| next.trim().is_empty());
                self.set_edit(Edit::Editing { draft, panel: Panel::Picker { query: next, chosen } })
            }
            (Edit::Editing { draft, panel: Panel::Picker { query, chosen } }, PagesEvent::Pick(view)) => {
                if self.catalogue.view(&view).is_none() {
                    return Outcome::Refused(Refusal(layout::not_installed(&view.kind)));
                }
                if chosen.as_ref() == Some(&view) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.set_edit(Edit::Editing { draft, panel: Panel::Picker { query, chosen: Some(view) } })
            }
            (Edit::Viewing | Edit::Editing { panel: Panel::Closed | Panel::Picker { .. }, .. }, PagesEvent::Add(view)) => self.added_view(view),
            (Edit::Viewing | Edit::Editing { panel: Panel::Closed | Panel::Picker { .. }, .. }, PagesEvent::AddDrawn(drawn)) => self.added_drawn(*drawn),
            (Edit::Editing { panel: Panel::Picker { .. }, .. }, PagesEvent::AddPreset(id)) => self.added_preset(id),
            (Edit::Editing { .. }, PagesEvent::Move(id, x, y)) => self.arranged(room, id, |cell| Some(Cell { x, y, ..cell })),
            (Edit::Editing { .. }, PagesEvent::Resize(id, w, h)) => self.arranged(room, id, |cell| Some(Cell { w, h, ..cell })),
            (Edit::Editing { .. }, PagesEvent::Remove(id)) => self.arranged(None, id, |_| None),
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

}
