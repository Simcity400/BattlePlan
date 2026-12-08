use crate::bits::{Bytes, Out};
use crate::cell::ColumnKind;
use crate::close::Class;
use crate::directory::{Refresh, TableSpec};
use crate::ids::TableId;
use crate::refused::Refused;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormKind {
    Totals,
    Log,
    Spans,
    Points,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Carry {
    None,
    Local,
    Union,
    Add,
    Concatenate,
    Continue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seed {
    Run,
    Branch,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FormDecl {
    pub name: String,
    pub kind: FormKind,
    pub carry: Carry,
    pub seed: Seed,
    pub carry_table: bool,
    pub version: u32,
    pub derived: bool,
}

pub const SPAN_FROM: u16 = 0;

pub const SPAN_BEGAN: u16 = 1;

pub const SPAN_VALUES: u16 = 2;

pub fn total_number(cell: u16) -> u16 {
    cell * 2
}

pub fn total_status(cell: u16) -> u16 {
    cell * 2 + 1
}

impl FormDecl {
    pub fn fact(name: String, kind: FormKind, carry: Carry, seed: Seed, carry_table: bool) -> FormDecl {
        FormDecl { name, kind, carry, seed, carry_table, version: 0, derived: false }
    }

    pub fn derived(name: String, kind: FormKind, carry: Carry, seed: Seed, carry_table: bool, version: u32) -> FormDecl {
        FormDecl { name, kind, carry, seed, carry_table, version, derived: true }
    }

    pub(crate) fn write(&self, out: &mut Out) {
        out.blob(self.name.as_bytes());
        out.u8(match self.kind {
            FormKind::Totals => 0,
            FormKind::Log => 1,
            FormKind::Spans => 2,
            FormKind::Points => 3,
        });
        out.u8(match self.carry {
            Carry::None => 0,
            Carry::Local => 1,
            Carry::Union => 2,
            Carry::Add => 3,
            Carry::Concatenate => 4,
            Carry::Continue => 5,
        });
        out.u8(match self.seed {
            Seed::Run => 0,
            Seed::Branch => 1,
        });
        out.u8(u8::from(self.carry_table));
        out.varint(u64::from(self.version));
        out.u8(u8::from(self.derived));
        crate::directory::write_extensions(out, &[]);
    }

    pub(crate) fn read(bytes: &mut Bytes<'_>) -> Result<FormDecl, Refused> {
        Self::read_with(bytes, false)
    }

    pub(crate) fn read_v18(bytes: &mut Bytes<'_>) -> Result<FormDecl, Refused> {
        Self::read_with(bytes, true)
    }

    fn read_with(bytes: &mut Bytes<'_>, legacy_v18: bool) -> Result<FormDecl, Refused> {
        let bad = |detail: &'static str| Refused::damaged("a form's declaration", detail);
        let name = String::from_utf8(bytes.blob()?.to_vec()).map_err(|_| bad("has a name that is not UTF-8"))?;
        let kind = match bytes.u8()? {
            0 => FormKind::Totals,
            1 => FormKind::Log,
            2 => FormKind::Spans,
            3 => FormKind::Points,
            _ => return Err(bad("names an unknown form")),
        };
        let carry = match bytes.u8()? {
            0 => Carry::None,
            1 => Carry::Local,
            2 => Carry::Union,
            3 => Carry::Add,
            4 => Carry::Concatenate,
            5 => Carry::Continue,
            _ => return Err(bad("names an unknown carry law")),
        };
        let seed = match bytes.u8()? {
            0 => Seed::Run,
            1 => Seed::Branch,
            _ => return Err(bad("names an unknown seed")),
        };
        let carry_table = bytes.u8()? != 0;
        let (version, derived) = if legacy_v18 {
            (0, !name.starts_with("recorder."))
        } else {
            let version = bytes.varint_u32()?;
            let derived = bytes.u8()? != 0;
            crate::directory::skip_extensions(bytes)?;
            (version, derived)
        };
        Ok(FormDecl { name, kind, carry, seed, carry_table, version, derived })
    }
}

pub fn spans_spec(table: TableId, values: &[(ColumnKind, Class)]) -> TableSpec {
    let mut fields = vec![(ColumnKind::Number, Class::Rare), (ColumnKind::Number, Class::Rare)];
    fields.extend_from_slice(values);
    TableSpec::state(table, Refresh::Hourly, false, &fields)
}

pub fn totals_spec(table: TableId, cells: &[Class]) -> TableSpec {
    let fields: Vec<(ColumnKind, Class)> = cells.iter().flat_map(|&class| [(ColumnKind::Number, class), (ColumnKind::Bytes, Class::Rare)]).collect();
    TableSpec::state(table, Refresh::Hourly, false, &fields)
}
