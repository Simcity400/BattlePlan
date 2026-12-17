use recorder_derive_framework::framework::{Hour, Output, Read, Rows, Uses, Writer};
use replay_columnar::leaf::Writer as Bytes;
use replay_columnar::manifest::Status;
use replay_data::rows::TableId;
use std::io;

pub struct TemperatureContent;

impl Writer for TemperatureContent {
    fn name(&self) -> &'static str {
        "TemperatureContent"
    }

    fn version(&self) -> u32 {
        1
    }

    fn tables(&self) -> &'static [Output] {
        &[Output::State(TableId::TemperatureContent)]
    }

    fn reads(&self) -> &'static [Read] {
        &[]
    }

    fn definitions(&self) -> &'static [Uses] {
        &[]
    }

    fn start(&mut self) {}

    fn hour(&mut self, _hour: &Hour<'_>, out: &mut Rows) -> io::Result<()> {
        out.status(TableId::TemperatureContent, Status::NotRecorded);
        Ok(())
    }

    fn save(&self, _blob: &mut Bytes) -> io::Result<()> {
        Ok(())
    }

    fn load(&mut self, blob: &[u8]) -> io::Result<()> {
        if blob.is_empty() {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::InvalidData, "TemperatureContent's state holds nothing"))
        }
    }
}
