use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;

pub(crate) const FEATURE: u32 = 1 << 4;

pub fn enabled(frame: &DecodedFrame) -> Result<bool, String> {
    match frame.complete::<tables::SimulationFeatures>() {
        Ok([features]) => Ok(features.dlc_mask & FEATURE != 0),
        Ok(_) => Err("naval mines DLC feature: the DLC mask needs one SimulationFeatures row".into()),
        Err(why) => Err(why.to_string()),
    }
}
