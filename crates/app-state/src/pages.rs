use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::layout::{self, Catalogue, Cell, Change, Layout, LayoutId, PageId, PagesDocument, Placement, PlacementId, ViewRef, NEW_PAGE};
use crate::machine::{table, Event, Ignored, Kind, Machine, Outcome, Refusal, Token, Transition};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Panel {
    Closed,
    Picker { query: String, chosen: Option<ViewRef> },
    Naming { name: String },
    Saving { name: String, document: Box<PagesDocument> },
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
    ChooseLayout(LayoutId),
    DeleteLayout(LayoutId),
    Edit,
    Done,
    Discard,
    Reset,
    Confirm,
    Back,
    Picker,
    Query(String),
    Pick(ViewRef),
    Add(ViewRef),
    Move(PlacementId, u16, u16),
    Resize(PlacementId, u16, u16),
    Remove(PlacementId),
    Name(String),
    Save(SaveAs),
    #[serde(skip)]
    Change(PlacementId, Change),
    AddBelow { source: PlacementId, view: ViewRef },
    #[serde(skip)]
    Written,
    #[serde(skip)]
    CommitAll,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PagesEffect {
    Save(PagesDocument),
}

impl Kind for PagesEvent {
    fn kind(&self) -> &'static str {
        match self {
            PagesEvent::Show(_) => "show",
            PagesEvent::AddPage => "add-page",
            PagesEvent::BeginRename(_) => "begin-rename",
            PagesEvent::MovePage(..) => "move-page",
            PagesEvent::DeletePage(_) => "delete-page",
            PagesEvent::ResetPages => "reset-pages",
            PagesEvent::ChooseLayout(_) => "choose-layout",
            PagesEvent::DeleteLayout(_) => "delete-layout",
            PagesEvent::Edit => "edit",
            PagesEvent::Done => "done",
            PagesEvent::Discard => "discard",
            PagesEvent::Reset => "reset",
            PagesEvent::Confirm => "confirm",
            PagesEvent::Back => "back",
            PagesEvent::Picker => "picker",
            PagesEvent::Query(_) => "query",
            PagesEvent::Pick(_) => "pick",
            PagesEvent::Add(_) => "add",
            PagesEvent::Move(..) => "move",
            PagesEvent::Resize(..) => "resize",
            PagesEvent::Remove(_) => "remove",
            PagesEvent::Name(_) => "name",
            PagesEvent::Save(_) => "save",
            PagesEvent::Change(..) => "change",
            PagesEvent::AddBelow { .. } => "add-below",
            PagesEvent::Written => "written",
            PagesEvent::CommitAll => "commit-all",
        }
    }
}

impl Event for PagesEvent {}

impl Kind for PagesEffect {
    fn kind(&self) -> &'static str {
        "save"
    }
}

pub const FINISH_EDITING: &str = "Finish editing this layout first.";
pub const KEEP_A_PAGE: &str = "Keep at least one page";
pub const KEEP_A_LAYOUT: &str = "Keep at least one layout.";
pub const NO_PAGE: &str = "That page no longer exists.";
pub const NO_LAYOUT: &str = "That layout no longer exists.";
pub const NO_WIDGET: &str = "That widget is no longer on this layout.";
pub const NAME_A_LAYOUT: &str = "Enter a layout name.";
pub const NAME_A_PAGE: &str = "Enter a page name.";
pub const NOT_SAVED: &str = "Couldn’t save this layout. Your changes are still here.";

pub fn taken(name: &str) -> String {
    format!("“{name}” is already a layout. Choose another name.")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pages {
    doc: PagesDocument,
    edits: BTreeMap<PageId, Edit>,
    task: PageTask,
    catalogue: Catalogue,
}

impl Pages {
    pub fn new(catalogue: Catalogue, saved: Option<PagesDocument>) -> Self {
        let document = saved.filter(|doc| crate::document::Document::check(doc).is_ok()).unwrap_or_else(|| catalogue.document());
        Pages { doc: document, edits: BTreeMap::new(), task: PageTask::Idle, catalogue }
    }

    pub fn document(&self) -> &PagesDocument {
        &self.doc
    }

    pub fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }

    pub fn shown(&self) -> &PageId {
        &self.document().shown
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
        self.document().pages.iter().filter(|page| self.dirty(&page.id)).map(|page| (page.id.clone(), page.label.clone())).collect()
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

    fn arranged(&mut self, rearrange: impl FnOnce(Vec<Placement>, &Catalogue) -> Option<Vec<Placement>>) -> Outcome<PagesEffect> {
        let catalogue = self.catalogue.clone();
        let Some((draft, panel)) = self.draft_mut() else { return Outcome::Ignored(Ignored::NotNow) };
        if *panel != Panel::Closed {
            return Outcome::Ignored(Ignored::NotNow);
        }
        match rearrange(draft.clone(), &catalogue) {
            None => Outcome::refuse(NO_WIDGET),
            Some(next) if next == *draft => Outcome::Ignored(Ignored::Unchanged),
            Some(next) => {
                *draft = next;
                Outcome::none()
            }
        }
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
                let page = doc.add_page(NEW_PAGE);
                doc.shown = page.clone();
                let outcome = self.edited(doc, edits);
                if outcome.applied() {
                    self.task = PageTask::Renaming { page, label: NEW_PAGE.into() };
                }
                outcome
            }
            PagesEvent::BeginRename(page) => {
                let Some(entry) = doc.page(&page) else { return Outcome::refuse(NO_PAGE) };
                self.task = PageTask::Renaming { label: entry.label.clone(), page };
                Outcome::none()
            }
            PagesEvent::MovePage(page, shift) => {
                let Some(at) = doc.pages.iter().position(|entry| entry.id == page) else { return Outcome::refuse(NO_PAGE) };
                let to = match shift {
                    Shift::Up => at.checked_sub(1),
                    Shift::Down => Some(at + 1).filter(|to| *to < doc.pages.len()),
                };
                let Some(to) = to else { return Outcome::Ignored(Ignored::NotNow) };
                doc.pages.swap(at, to);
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
                let label = label.trim().to_owned();
                self.task = PageTask::Idle;
                match doc.page_mut(&page) {
                    Some(entry) if !label.is_empty() && entry.label != label => {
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

    fn added_below(&mut self, source: PlacementId, view: ViewRef) -> Outcome<PagesEffect> {
        let catalogue = self.catalogue.clone();
        let below = |placements: &[Placement]| -> Result<Vec<Placement>, Refusal> {
            let placement = catalogue.placement(&view, layout::fresh_placement(placements), None).ok_or_else(|| Refusal(layout::not_installed(&view.kind)))?;
            layout::add_below(placements.to_vec(), source, placement).ok_or_else(|| Refusal::new(NO_WIDGET))
        };
        if let Some((draft, _)) = self.draft_mut() {
            return match below(draft) {
                Err(refusal) => Outcome::Refused(refusal),
                Ok(next) => {
                    *draft = next;
                    Outcome::none()
                }
            };
        }
        let mut doc = self.document().clone();
        let layout = doc.page_mut(&doc.shown.clone()).expect("the shown page exists").layout_mut();
        match below(&layout.placements) {
            Err(refusal) => Outcome::Refused(refusal),
            Ok(next) => {
                layout.placements = next;
                self.save(doc)
            }
        }
    }

    fn layout_event(&mut self, event: PagesEvent) -> Outcome<PagesEffect> {
        if !matches!(self.edit(self.shown()), Edit::Viewing) {
            return Outcome::refuse(FINISH_EDITING);
        }
        let mut doc = self.document().clone();
        let page = doc.page_mut(&doc.shown.clone()).expect("the shown page exists");
        match event {
            PagesEvent::ChooseLayout(id) => {
                if !page.layouts.iter().any(|layout| layout.id == id) {
                    return Outcome::refuse(NO_LAYOUT);
                }
                if page.current == id {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                page.current = id;
            }
            PagesEvent::DeleteLayout(id) => {
                let Some(at) = page.layouts.iter().position(|layout| layout.id == id) else { return Outcome::refuse(NO_LAYOUT) };
                if page.layouts.len() == 1 {
                    return Outcome::refuse(KEEP_A_LAYOUT);
                }
                page.layouts.remove(at);
                if page.current == id {
                    page.current = page.layouts[0].id;
                }
            }
            _ => unreachable!("layout_event takes only layout events"),
        }
        self.save(doc)
    }

    fn saved_as(&mut self, how: SaveAs) -> Outcome<PagesEffect> {
        let page = self.shown().clone();
        let (draft, name) = match self.edits.get(&page).cloned() {
            Some(Edit::Editing { draft, panel: Panel::Naming { name } | Panel::Saving { name, .. } }) => (draft, name),
            _ => return Outcome::Ignored(Ignored::NotNow),
        };
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Outcome::refuse(NAME_A_LAYOUT);
        }
        let mut doc = self.document().clone();
        let entry = doc.page_mut(&page).expect("the shown page exists");
        let current = entry.current;
        let clash = entry.layouts.iter().find(|layout| layout.name.to_lowercase() == name.to_lowercase() && (how == SaveAs::New || layout.id != current));
        if let Some(clash) = clash {
            return Outcome::Refused(Refusal(taken(&clash.name)));
        }
        match how {
            SaveAs::Update => {
                let layout = entry.layout_mut();
                layout.name = name.clone();
                layout.placements = draft.clone();
            }
            SaveAs::New => {
                let id = LayoutId(entry.layouts.iter().map(|layout| layout.id.0).max().unwrap_or(0) + 1);
                entry.layouts.push(Layout { id, name: name.clone(), placements: draft.clone() });
                entry.current = id;
            }
        }
        if let Err(refusal) = crate::document::Document::check(&doc) {
            return Outcome::Refused(refusal);
        }
        self.edits.insert(page, Edit::Editing { draft, panel: Panel::Saving { name, document: Box::new(doc.clone()) } });
        Outcome::one(PagesEffect::Save(doc))
    }

    fn commit_all(&mut self) -> Outcome<PagesEffect> {
        let mut doc = self.doc.clone();
        let mut edits = BTreeMap::new();
        for (page, edit) in &self.edits {
            match (edit, doc.page_mut(page)) {
                (Edit::Editing { panel: Panel::Saving { .. }, .. }, _) => {
                    edits.insert(page.clone(), edit.clone());
                }
                (Edit::Editing { draft, .. }, Some(entry)) => entry.layout_mut().placements = draft.clone(),
                _ => {}
            }
        }
        if doc == self.doc && edits == self.edits && self.task == PageTask::Idle {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        let outcome = self.edited(doc, edits);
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

    const TABLE: &'static [Transition] = PAGES_TABLE;
    const RESTING: &'static [&'static str] = &["viewing", "editing"];

    fn step(&mut self, event: PagesEvent) -> Outcome<PagesEffect> {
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
                | PagesEvent::ChooseLayout(_)
                | PagesEvent::DeleteLayout(_)
                | PagesEvent::Change(..)
                | PagesEvent::AddBelow { .. }
        );
        if panel_open && structural {
            return Outcome::Ignored(Ignored::NotNow);
        }
        match (edit, event) {
            (_, event @ (PagesEvent::Show(_) | PagesEvent::AddPage | PagesEvent::BeginRename(_) | PagesEvent::MovePage(..) | PagesEvent::DeletePage(_) | PagesEvent::ResetPages)) => self.page_event(event),
            (_, PagesEvent::AddBelow { source, view }) => self.added_below(source, view),
            (_, event @ (PagesEvent::ChooseLayout(_) | PagesEvent::DeleteLayout(_))) => self.layout_event(event),
            (_, PagesEvent::Change(id, change)) => self.changed(id, change),
            (Edit::Viewing, PagesEvent::Edit) => self.set_edit(Edit::Editing { draft: saved, panel: Panel::Closed }),
            (Edit::Editing { draft, panel: Panel::Closed }, PagesEvent::Done) if dirty => {
                let name = self.document().shown().layout().name.clone();
                self.set_edit(Edit::Editing { draft, panel: Panel::Naming { name } })
            }
            (Edit::Editing { panel: Panel::Closed, .. }, PagesEvent::Done) => self.set_edit(Edit::Viewing),
            (Edit::Editing { draft, panel: Panel::Closed | Panel::Naming { .. } | Panel::Saving { .. } }, PagesEvent::Discard) if dirty => self.set_edit(Edit::Editing { draft, panel: Panel::ConfirmDiscard }),
            (Edit::Editing { panel: Panel::Closed, .. }, PagesEvent::Discard) => self.set_edit(Edit::Viewing),
            (Edit::Editing { draft, panel: Panel::Closed }, PagesEvent::Reset) => self.set_edit(Edit::Editing { draft, panel: Panel::ConfirmReset }),
            (Edit::Editing { panel: Panel::ConfirmDiscard, .. }, PagesEvent::Confirm) => self.set_edit(Edit::Viewing),
            (Edit::Editing { panel: Panel::ConfirmReset, .. }, PagesEvent::Confirm) => {
                let draft = self.catalogue.defaults(&page);
                self.set_edit(Edit::Editing { draft, panel: Panel::Closed })
            }
            (Edit::Editing { draft, panel }, PagesEvent::Back) if panel != Panel::Closed => self.set_edit(Edit::Editing { draft, panel: Panel::Closed }),
            (Edit::Editing { draft, panel: Panel::Closed }, PagesEvent::Picker) => self.set_edit(Edit::Editing { draft, panel: Panel::Picker { query: String::new(), chosen: None } }),
            (Edit::Editing { draft, panel: Panel::Picker { query, chosen } }, PagesEvent::Query(next)) => {
                if query == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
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
            (Edit::Editing { draft, panel: panel @ Panel::Picker { .. } }, PagesEvent::Add(view)) => {
                let Some(placement) = self.catalogue.placement(&view, layout::fresh_placement(&draft), None) else {
                    return Outcome::Refused(Refusal(layout::not_installed(&view.kind)));
                };
                self.set_edit(Edit::Editing { draft: layout::add(draft, placement), panel })
            }
            (Edit::Editing { .. }, PagesEvent::Move(id, x, y)) => self.arranged(|draft, catalogue| {
                let placement = draft.iter().find(|placement| placement.id == id)?;
                let (cell, min) = (placement.cell, catalogue.minimum(&placement.view));
                layout::arrange(draft, id, Cell { x, y, ..cell }, min)
            }),
            (Edit::Editing { .. }, PagesEvent::Resize(id, w, h)) => self.arranged(|draft, catalogue| {
                let placement = draft.iter().find(|placement| placement.id == id)?;
                let (cell, min) = (placement.cell, catalogue.minimum(&placement.view));
                layout::arrange(draft, id, Cell { w, h, ..cell }, min)
            }),
            (Edit::Editing { .. }, PagesEvent::Remove(id)) => self.arranged(|draft, _| layout::remove(draft, id)),
            (Edit::Editing { draft, panel: Panel::Naming { name } }, PagesEvent::Name(next)) => {
                if name == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.set_edit(Edit::Editing { draft, panel: Panel::Naming { name: next } })
            }
            (Edit::Editing { panel: Panel::Naming { .. } | Panel::Saving { .. }, .. }, PagesEvent::Save(how)) => self.saved_as(how),
            (Edit::Editing { draft, panel: Panel::Saving { .. } }, PagesEvent::Name(name)) => self.set_edit(Edit::Editing { draft, panel: Panel::Naming { name } }),
            (Edit::Editing { panel: Panel::Saving { document, .. }, .. }, PagesEvent::Written) => {
                self.doc = *document;
                self.set_edit(Edit::Viewing)
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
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
            Edit::Editing { panel: Panel::Naming { .. }, .. } => "naming",
            Edit::Editing { panel: Panel::Saving { .. }, .. } => "saving",
            Edit::Editing { panel: Panel::ConfirmDiscard, .. } => "confirming-discard",
            Edit::Editing { panel: Panel::ConfirmReset, .. } => "confirming-reset",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        Vec::new()
    }
}

const PAGES_TABLE: &[Transition] = table! {
    "viewing", "add-page" => "renaming-page" ["save"];
    "editing", "add-page" => "renaming-page" ["save"];
    "viewing", "begin-rename" => "renaming-page";
    "editing", "begin-rename" => "renaming-page";
    "renaming-page", "name" => "renaming-page";
    "renaming-page", "confirm" => "viewing" ["save"];
    "renaming-page", "confirm" => "editing" ["save"];
    "renaming-page", "confirm" => "viewing";
    "renaming-page", "confirm" => "editing";
    "renaming-page", "back" => "viewing";
    "renaming-page", "back" => "editing";
    "viewing", "delete-page" => "confirming-delete";
    "editing", "delete-page" => "confirming-delete";
    "confirming-delete", "confirm" => "viewing" ["save"];
    "confirming-delete", "confirm" => "editing" ["save"];
    "confirming-delete", "back" => "viewing";
    "confirming-delete", "back" => "editing";
    "viewing", "add-below" => "viewing" ["save"];
    "editing", "add-below" => "editing";
    "confirming-discard", "back" => "editing";
    "confirming-discard", "confirm" => "viewing";
    "confirming-reset", "back" => "editing";
    "confirming-reset", "confirm" => "editing";
    "editing", "change" => "editing";
    "editing", "discard" => "confirming-discard";
    "editing", "discard" => "viewing";
    "editing", "done" => "naming";
    "editing", "done" => "viewing";
    "editing", "move" => "editing";
    "editing", "move-page" => "editing" ["save"];
    "editing", "picker" => "picking";
    "editing", "remove" => "editing";
    "editing", "reset" => "confirming-reset";
    "editing", "reset-pages" => "viewing" ["save"];
    "editing", "resize" => "editing";
    "editing", "show" => "editing" ["save"];
    "editing", "show" => "viewing" ["save"];
    "naming", "back" => "editing";
    "naming", "discard" => "confirming-discard";
    "naming", "name" => "naming";
    "naming", "save" => "saving" ["save"];
    "saving", "save" => "saving" ["save"];
    "saving", "name" => "naming";
    "saving", "discard" => "confirming-discard";
    "saving", "back" => "editing";
    "saving", "written" => "viewing";
    "viewing", "commit-all" => "viewing" ["save"];
    "viewing", "commit-all" => "viewing";
    "editing", "commit-all" => "viewing" ["save"];
    "editing", "commit-all" => "viewing";
    "picking", "commit-all" => "viewing" ["save"];
    "picking", "commit-all" => "viewing";
    "naming", "commit-all" => "viewing" ["save"];
    "confirming-discard", "commit-all" => "viewing" ["save"];
    "confirming-reset", "commit-all" => "viewing" ["save"];
    "confirming-reset", "commit-all" => "viewing";
    "saving", "commit-all" => "saving" ["save"];
    "renaming-page", "commit-all" => "viewing";
    "renaming-page", "commit-all" => "viewing" ["save"];
    "confirming-delete", "commit-all" => "viewing";
    "confirming-delete", "commit-all" => "viewing" ["save"];
    "picking", "add" => "picking";
    "picking", "back" => "editing";
    "picking", "pick" => "picking";
    "picking", "query" => "picking";
    "viewing", "change" => "viewing" ["save"];
    "viewing", "choose-layout" => "viewing" ["save"];
    "viewing", "delete-layout" => "viewing" ["save"];
    "viewing", "edit" => "editing";
    "viewing", "move-page" => "viewing" ["save"];
    "viewing", "reset-pages" => "viewing" ["save"];
    "viewing", "show" => "editing" ["save"];
    "viewing", "show" => "viewing" ["save"];
};
