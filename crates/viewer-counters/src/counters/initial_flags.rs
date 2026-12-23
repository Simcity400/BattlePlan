
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use std::io;
use std::sync::Arc;
use super::ideology_groups;
use viewer_counter_kit::{Countries};
use viewer_foundation::country_index::CountryIndex;
use viewer_foundation::tables::core;


pub fn initial_small_flag_keys(frame: &DecodedFrame) -> io::Result<Vec<String>> {
    Ok(countries(frame)?.small_flag_keys())
}

pub fn flags_by_country(frame: &DecodedFrame) -> io::Result<Vec<Vec<String>>> {
    Ok(countries(frame)?.flags_by_country())
}

fn countries(frame: &DecodedFrame) -> io::Result<Countries> {
    let index = Arc::new(CountryIndex::read(frame)?);
    let source = core::<tables::Countries>(frame)?;
    let country_rows = source
        .iter()
        .map(|country| (country.canonical_slot, country))
        .collect();
    Ok(Countries {
        index: Some(index),
        groups: ideology_groups(frame, &country_rows)?,
        ..Default::default()
    })
}
