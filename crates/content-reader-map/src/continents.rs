use content_reader_parser::fields::invalid;
use content_reader_script::native::{self, Shape};
use std::{collections::BTreeSet, io};

pub fn names(input: &[u8]) -> io::Result<Vec<String>> {
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(()),
        None,
        &mut |(), field| {
            if field.keyword_is("continents") {
                Shape::RawList
            } else {
                Shape::Skip
            }
        },
    );
    if let Some(cause) = read.unsettled {
        return Err(invalid(format!("the continent file: {cause}")));
    }
    let mut names = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in read
        .items
        .iter()
        .filter(|item| item.keyword_is("continents"))
        .flat_map(|item| item.value.items().unwrap_or_default())
    {
        let name = entry
            .value
            .c_str()
            .map_err(|error| invalid(format!("the continent file: {error}")))?
            .to_ascii_lowercase();
        if name.is_empty() || !seen.insert(name.clone()) {
            return Err(invalid(
                "the continent file has an empty or duplicate continent",
            ));
        }
        names.push(name);
    }
    if !read.items.iter().any(|item| item.keyword_is("continents")) {
        return Err(invalid("the continent file has no continents list"));
    }
    Ok(names)
}
