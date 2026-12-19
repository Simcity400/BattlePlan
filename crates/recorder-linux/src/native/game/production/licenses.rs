use super::{Block, Game, Result, Rva, TableRows, status};
use engine_native::cproduction_status::equipment_license as license;
use replay_data::rows::{ProductionLicenseRecordRow, ProductionLicenseRow};

const LICENSE_STATUS: Rva = Rva(0x43b0cd8);
const LICENSE: Rva = Rva(0x43b0c78);
const LICENSE_MANAGER: usize = 0x190;

impl Game {
    fn license_pointers(&self, status: usize, offset: usize) -> Result<Vec<usize>> {
        self.check(
            status + LICENSE_MANAGER,
            LICENSE_STATUS,
            "native production license status type mismatch",
        )?;
        self.pointers(status, offset)
    }

    pub(super) fn licenses(&self, sources: &[(u32, usize)]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(country, status) in sources {
            let variants = self.license_pointers(status, status::LICENSES)?;
            for (ordinal, variant) in variants.into_iter().enumerate() {
                rows.push(ProductionLicenseRow {
                    country,
                    ordinal: ordinal as u32,
                    variant: self.variant(variant)?,
                });
            }
        }
        Ok(TableRows::ProductionLicenses(rows))
    }

    pub(super) fn license_records(&self, sources: &[(u32, usize)]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(owner, status) in sources {
            let records = self.license_pointers(status, status::LICENSE_RECORDS)?;
            for (ordinal, pointer) in records.into_iter().enumerate() {
                let body = Block::<{ license::SIZE }>::read(self, pointer)?;
                if body.pointer(0)? != self.site(LICENSE)?
                    || body.field::<u32>(license::OWNER)? != owner
                {
                    return Err("native production license type or owner mismatch");
                }
                let equipment = self
                    .pointers(pointer, license::EQUIPMENT)?
                    .into_iter()
                    .map(|equipment| self.variant(equipment))
                    .collect::<Result<Vec<_>>>()?;
                rows.push(ProductionLicenseRecordRow {
                    owner,
                    ordinal: ordinal as u32,
                    giver: body.field(license::GIVER)?,
                    lended_cic: body.field(license::LENDED_CIC)?,
                    required_cic: body.field(license::REQUIRED_CIC)?,
                    start_date: body.field(license::START_DATE)?,
                    parent: self.variant(body.pointer(license::PARENT)?)?,
                    operand_raw: body.field(license::UNSERIALIZED_OPERAND)?,
                    equipment,
                });
            }
        }
        Ok(TableRows::ProductionLicenseRecords(rows))
    }
}
