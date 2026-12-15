use recorder_derive_framework::framework::{Definition, Hour, Output, Read, Rows, Uses, Writer};
use replay_columnar::leaf::Writer as Bytes;
use replay_data::rows::{TableId, TemperatureFacts};
use replay_data::value::EncodeValue as _;
use std::io;

const USES: &[Uses] = &[Uses { definition: Definition::Temperature, required: true }];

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
        USES
    }

    fn start(&mut self) {}

    fn hour(&mut self, hour: &Hour<'_>, out: &mut Rows) -> io::Result<()> {
        let content = hour.definitions().temperature().map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why.to_owned()))?;
        let mut bytes = Vec::new();
        TemperatureFacts::of(content).encode_value(&mut bytes)?;
        let cell = out.opaque(bytes);
        out.set(TableId::TemperatureContent, 0, vec![cell]);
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

#[cfg(test)]
mod tests;
