use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_script::{key_names::KeyNames, modifiers::{self, Modifiers}, native::{self, Shape}, scope::ScopeKind};
use content_reader_parser::parser::{Item, Value, c_string};
use std::io;

#[derive(Clone, Debug, Default)]
pub struct Medal {
    pub name: Vec<u8>,
    pub source: String,
    pub unit: Modifiers,
    pub leader: Modifiers,
    pub ship: Modifiers,
    pub officer_xp: Option<Value>,
    pub icon: Option<Vec<u8>>,
    pub frame: Option<u32>,
    pub on_grant: Vec<Item>,
    pub refusals: Vec<String>,
}
#[derive(Clone, Debug, Default)]
pub struct Medals {
    pub definitions: Vec<Medal>,
    pub refusals: Vec<String>,
}
#[derive(Clone, Copy)]
enum Node {
    Top,
    Entries,
    Medal,
    Modifier(modifiers::Node),
}
impl Medals {
    pub fn load(layers: &ResolvedLayers, registry: modifiers::Registry<'_>) -> io::Result<Self> {
        let names = layers.key_names(content_reader_defines::defines::read)?;
        let mut medals = Self::default();
        for path in script_files::paths(layers, "common/unit_medals/", Some(".txt"))? {
            medals.read(&path.text(), &path.read(layers)?, &names, registry);
        }
        Ok(medals)
    }
    fn read(
        &mut self,
        path: &str,
        bytes: &[u8],
        names: &KeyNames,
        registry: modifiers::Registry<'_>,
    ) {
        let mut unresolved = Vec::new();
        let read = native::read(
            bytes,
            native::Mode::KeepMark,
            native::Top::File(Node::Top),
            Some(names),
            &mut |node, field| match node {
                Node::Top if field.keyword_is("unit_medals") => Shape::Object(Node::Entries),
                Node::Top => Shape::Skip,
                Node::Entries => Shape::Object(Node::Medal),
                Node::Medal => match field.keyword().as_deref() {
                    Some(b"unit_modifiers" | b"leader_modifiers" | b"ship_modifiers") => {
                        Shape::Object(Node::Modifier(modifiers::Node::Modifier))
                    }
                    Some(b"available") => Shape::Trigger,
                    Some(b"one_time_effect") => Shape::EffectIn(ScopeKind::Unit.bit()),
                    Some(b"officer_xp") => Shape::Expression,
                    Some(b"icon" | b"frame" | b"cost") => Shape::One,
                    _ => Shape::Skip,
                },
                Node::Modifier(node) => {
                    modifiers::shape(node, field, registry, &mut unresolved).map(Node::Modifier)
                }
            },
        );
        if let Some(gap) = read.unsettled {
            self.refusals
                .push(format!("{path} line {}: {}", gap.line, gap.what));
        }
        self.refusals
            .extend(unresolved.into_iter().map(|why| format!("{path}: {why}")));
        for root in read.items {
            if root.keyword().map(|key| key.folded()).as_deref() != Some(b"unit_medals") {
                continue;
            }
            for entry in root.value.items().unwrap_or_default() {
                let Some(name) = &entry.key else {
                    continue;
                };
                let mut medal = Medal {
                    name: c_string(name).to_vec(),
                    source: path.into(),
                    ..Default::default()
                };
                for item in entry.value.items().unwrap_or_default() {
                    match item.keyword().map(|key| key.folded()).as_deref() {
                        Some(b"unit_modifiers") => {
                            medal.unit.read_all(item.value.items().unwrap_or_default())
                        }
                        Some(b"leader_modifiers") => medal
                            .leader
                            .read_all(item.value.items().unwrap_or_default()),
                        Some(b"ship_modifiers") => {
                            medal.ship.read_all(item.value.items().unwrap_or_default())
                        }
                        Some(b"one_time_effect") => medal
                            .on_grant
                            .extend_from_slice(item.value.items().unwrap_or_default()),
                        Some(b"officer_xp") => medal.officer_xp = Some(item.value.clone()),
                        Some(b"icon") => medal.icon = item.value.scalar().map(|icon| c_string(icon).to_vec()),
                        Some(b"frame") => medal.frame = item.value.scalar().and_then(|frame| std::str::from_utf8(c_string(frame)).ok()?.parse().ok()),
                        _ => {}
                    }
                }
                for block in [&medal.unit, &medal.leader, &medal.ship] {
                    if let Some(why) = block.unheld.cause() {
                        medal
                            .refusals
                            .push(format!("{}: {why}", String::from_utf8_lossy(&medal.name)));
                    }
                }
                self.definitions.push(medal);
            }
        }
    }
    pub fn get(&self, ordinal: i32, name: &[u8]) -> Result<&Medal, String> {
        if let Some(why) = self.refusals.first() {
            return Err(why.clone());
        }
        self.definitions
            .get(
                ordinal
                    .checked_sub(1)
                    .and_then(|ordinal| usize::try_from(ordinal).ok())
                    .unwrap_or(usize::MAX),
            )
            .filter(|medal| medal.name.eq_ignore_ascii_case(c_string(name)))
            .ok_or_else(|| {
                format!(
                    "medal {} definition {ordinal} is absent from recorded content",
                    String::from_utf8_lossy(name)
                )
            })
    }
}
