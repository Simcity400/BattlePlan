use content_reader_key_names::key_name_products::KeyNamesExt as _;

use content_reader_script::native::{self, Shape};
use crate::{
    ResolvedLayers,
    fields::invalid,
    key_names::KeyNames,
    modifiers,
    parser::{
        c_string,
    },
    script_files,
};
use content_reader_script::color_reads::ColorReads;
use std::io;

#[derive(Default)]
pub struct Database {
    pub names: Vec<Vec<u8>>,
    pub colors: Vec<Option<ColorReads>>,
    pub notes: Vec<String>,
    gap: Option<String>,
}

impl Database {
    pub fn find(&self, name: &[u8]) -> Result<Option<&[u8]>, String> {
        if let Some(why) = &self.gap {
            return Err(format!("state-category definitions uncertain: {why}"));
        }
        Ok(self
            .names
            .iter()
            .find(|entry| entry.eq_ignore_ascii_case(c_string(name)))
            .map(Vec::as_slice))
    }

    pub fn color(&self, name: &[u8]) -> Result<Option<[f32; 4]>, String> {
        if let Some(why) = &self.gap {
            return Err(format!("state-category definitions uncertain: {why}"));
        }
        let index = self
            .names
            .iter()
            .position(|entry| entry.eq_ignore_ascii_case(c_string(name)))
            .ok_or_else(|| {
                format!(
                    "state category {} is not declared",
                    String::from_utf8_lossy(name)
                )
            })?;
        self.colors[index].as_ref().map(ColorReads::color).transpose()
    }

    fn insert(&mut self, name: Vec<u8>) -> usize {
        match self
            .names
            .iter()
            .position(|entry| entry.eq_ignore_ascii_case(&name))
        {
            Some(index) => index,
            None => {
                self.names.push(name);
                self.colors.push(None);
                self.names.len() - 1
            }
        }
    }

    fn read_colors(&mut self, index: usize, body: &[crate::parser::Item]) {
        for field in body.iter().filter(|field| field.keyword_is("color")) {
            self.colors[index].get_or_insert_default().read(field);
        }
    }

    fn merge(&mut self, parsed: Parsed) {
        self.notes.extend(parsed.database.notes);
        for (name, bodies) in parsed.database.names.into_iter().zip(parsed.bodies) {
            let index = self.insert(name);
            for body in bodies {
                self.read_colors(index, &body);
            }
        }
    }
}

struct Parsed {
    database: Database,
    bodies: Vec<Vec<Vec<crate::parser::Item>>>,
}

pub fn parse(input: &[u8], names: &KeyNames) -> io::Result<Database> {
    let parsed = parse_file(input, names)?;
    let mut database = Database::default();
    database.merge(parsed);
    Ok(database)
}

fn parse_file(input: &[u8], names: &KeyNames) -> io::Result<Parsed> {
    #[derive(Clone, Copy)]
    enum Node {
        File,
        Categories,
        Category,
        Maximums,
        Modifier(modifiers::Node),
    }
    let mut undecided = Vec::new();
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        Some(names),
        &mut |node, field| match node {
            Node::File if field.keyword_is("state_categories") => Shape::Object(Node::Categories),
            Node::File => Shape::Skip,
            Node::Categories => Shape::Object(Node::Category),
            Node::Category => match field.keyword().as_deref() {
                Some(b"color") => Shape::Color,
                Some(b"buildings_max_level") => Shape::Object(Node::Maximums),
                _ => modifiers::shape(
                    modifiers::Node::Modifier,
                    field,
                    &|key| modifiers::registered(key, Some(names)),
                    &mut undecided,
                )
                .map(Node::Modifier),
            },
            Node::Maximums => Shape::One,
            Node::Modifier(node) => modifiers::shape(
                node,
                field,
                &|key| modifiers::registered(key, Some(names)),
                &mut undecided,
            )
            .map(Node::Modifier),
        },
    );
    if let Some(cause) = read.unsettled {
        return Err(invalid(format!("state categories: {cause}")));
    }
    if let Some(cause) = undecided.first() {
        return Err(invalid(format!("state categories: {cause}")));
    }
    let mut database = Database::default();
    let mut bodies: Vec<Vec<Vec<crate::parser::Item>>> = Vec::new();
    database
        .notes
        .extend(read.misreads.iter().map(ToString::to_string));
    for root in read
        .items
        .iter()
        .filter(|item| item.keyword_is("state_categories"))
    {
        for item in root.value.items().unwrap_or_default() {
            let index = database.insert(c_string(item.key.as_deref().unwrap_or_default()).to_vec());
            if bodies.len() <= index {
                bodies.resize_with(index + 1, Vec::new);
            }
            bodies[index].push(item.value.items().unwrap_or_default().to_vec());
        }
    }
    Ok(Parsed { database, bodies })
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Database> {
    let names = layers.key_names(content_reader_defines::defines::read)?;
    let mut database = Database::default();
    for path in script_files::paths(layers, "common/state_category/", Some(".txt"))? {
        match parse_file(&path.read(layers)?, &names) {
            Ok(parsed) => database.merge(parsed),
            Err(why) => {
                let why = format!("State categories unavailable in {path}: {why}");
                database.gap.get_or_insert_with(|| why.clone());
                database.notes.push(why);
            }
        }
    }
    Ok(database)
}
