use super::{content::Content, rules::Text};
use engine_native::cname_group_member as member;
use engine_native_air::raid_tooltip_operands::*;
use content_reader_localisation::localisation::Argument as Arg;
use content_reader_localisation::localisation::Localisation;
use replay_data::{
    rows::DivisionStatusRow, rows::RaidRow, rows::RaidTooltipOperandRow, rows::Recorded,
    rows::tables,
};
use replay_frame::frame::DecodedSource;
use viewer_foundation::tooltip_text::localise;

pub struct Name<'a> {
    rows: Vec<&'a RaidTooltipOperandRow>,
    wing_name: Option<&'a Recorded<Option<Vec<u8>>>>,
    army: Option<&'a DivisionStatusRow>,
}

impl<'a> Name<'a> {
    pub fn new(frame: &'a dyn DecodedSource, raid: &RaidRow) -> Result<Self, String> {
        let id = u64::from(raid.id) << 32 | u64::from(raid.reference_type);
        let rows = frame
            .complete::<tables::RaidTooltipOperands>()
            .map_err(|e| e.to_string())?
            .iter()
            .filter(|r| r.raid == id)
            .collect();
        let wing_name = frame
            .complete::<tables::AirWings>()
            .ok()
            .and_then(|wings| wings.iter().find(|wing| wing.id == raid.air_wing))
            .map(|wing| &wing.name);
        let army = frame
            .complete::<tables::DivisionStatus>()
            .ok()
            .and_then(|rows| {
                rows.binary_search_by_key(&raid.unit, |row| row.division)
                    .ok()
                    .map(|at| &rows[at])
            })
            .filter(|_| raid.unit != 0);
        let out = Self {
            rows,
            wing_name,
            army,
        };
        if out.rows.iter().any(|r| r.kind == UNREADABLE) {
            return Err("raid operands were unreadable when recorded".into());
        }
        for (key, reference) in [(0, raid.unit), (1, raid.air_wing)] {
            if out.value(REFERENCES, key)? as u64 != reference {
                return Err("raid naming reference differs from recorded raid".into());
            }
        }
        Ok(out)
    }
    fn value(&self, kind: u32, key: u32) -> Result<i64, String> {
        self.rows
            .iter()
            .find(|r| r.kind == kind && r.key == key)
            .map(|r| r.raw)
            .ok_or_else(|| format!("raid naming operand {kind}:{key:#x} absent"))
    }
    fn string(&self, kind: u32) -> Result<Option<String>, String> {
        self.bytes(kind)?
            .map(String::from_utf8)
            .transpose()
            .map_err(|e| e.to_string())
    }
    fn bytes(&self, kind: u32) -> Result<Option<Vec<u8>>, String> {
        let mut lengths = self
            .rows
            .iter()
            .filter(|r| r.kind == kind && r.key == u32::MAX);
        let Some(row) = lengths.next() else {
            return Ok(None);
        };
        if lengths.next().is_some() {
            return Err("raid name length operand is duplicated".into());
        }
        let len = usize::try_from(row.raw).map_err(|_| "raid name length invalid")?;
        if len.div_ceil(8) > self.rows.len() {
            return Err("raid name byte chunks were not recorded in full".into());
        }
        let mut text = Vec::new();
        text.try_reserve(len).map_err(|e| e.to_string())?;
        for (index, row) in self
            .rows
            .iter()
            .filter(|r| r.kind == kind && r.key != u32::MAX)
            .enumerate()
        {
            let key = u32::try_from(index).map_err(|_| "raid name chunk overflow")?;
            if index >= len.div_ceil(8) || row.key != key {
                return Err("raid name byte chunks are duplicate, extra or out of order".into());
            }
            text.extend_from_slice(&row.raw.to_le_bytes()[..(len - text.len()).min(8)]);
        }
        if text.len() != len {
            return Err("raid name byte chunks were not recorded in full".into());
        }
        Ok(Some(text))
    }
    pub fn assigned(
        &self,
        content: &Content,
        loc: &Localisation,
        recorded_language: &str,
    ) -> Result<Option<Text>, String> {
        let has_unit =
            self.value(NAME, ARMY_RESOLVED)? != 0 || self.value(NAME, WING_RESOLVED)? != 0;
        if !has_unit || self.value(NAME, UNIT_RAID_RESOLVED)? == 0 {
            return Ok(None);
        }
        Ok(Some(self.description(content, loc, recorded_language)))
    }
    pub fn description(
        &self,
        content: &Content,
        loc: &Localisation,
        recorded_language: &str,
    ) -> Text {
        localise(
            loc,
            "raid_inst_unit_desc",
            &[(
                "NAME",
                Arg::Text(&self.raw(content, loc, recorded_language)?),
            )],
        )
    }
    fn raw(&self, content: &Content, loc: &Localisation, recorded_language: &str) -> Text {
        if self.value(NAME, ARMY_RESOLVED)? != 0 {
            if let Some(status) = self.army
                && !matches!(status.name, Recorded::NotRecorded)
            {
                return dashboard_text::unit_names::army_name(
                    status,
                    loc,
                    recorded_language,
                    || Err("the recorded cached name needs no name database".into()),
                );
            }
            return self.member(content, NAME, NAME_GROUP, CUSTOM_NAME, 0);
        }
        if self.value(NAME, WING_RESOLVED)? != 0 {
            match self.wing_name {
                Some(Recorded::Value(Some(bytes))) => {
                    return dashboard_text::scripted_text::stored_text(
                        loc,
                        recorded_language,
                        bytes,
                        "raid wing name",
                    );
                }
                Some(Recorded::Value(None)) => {
                    return Err(
                        "AirWings stored wing name unavailable: guarded read or name arena refusal"
                            .into(),
                    );
                }
                Some(Recorded::NotRecorded) | None => {}
            }
            if let Ok(code) = self.value(WING_NAME, u32::MAX)
                && code < 0
            {
                return Err(format!(
                    "raid wing name was not recorded: {}",
                    wing_name_error(code)
                ));
            }
            let bytes = self
                .bytes(WING_NAME)
                .map_err(|reason| format!("raid wing name was not recorded: {reason}"))?
                .ok_or("raid wing name was not recorded")?;
            return dashboard_text::scripted_text::stored_text(
                loc,
                recorded_language,
                &bytes,
                "raid wing name",
            );
        }
        Ok(String::new())
    }
    fn member(
        &self,
        content: &Content,
        scalar: u32,
        group: u32,
        custom: u32,
        expected: i64,
    ) -> Text {
        if let Some(text) = self.string(custom)? {
            return Ok(text);
        }
        if self.value(scalar, member::FLAG_B as u32)? != 0
            && self.value(scalar, member::OVERRIDE_NAME_LENGTH as u32)? != 0
        {
            return Err("programmatic unit name has no retained localisation provenance".into());
        }
        if self.value(scalar, member::TYPE as u32)? != expected {
            return Err(format!(
                "unsupported name-group member type for naming family {scalar}"
            ));
        }
        let group = self
            .string(group)?
            .ok_or("name uses generated fallback without retained choice provenance")?;
        content.unit_names.as_ref().map_err(Clone::clone)?.name(
            &group,
            self.value(scalar, member::ORDER as u32)? as i32,
            self.value(scalar, member::FLAG_A as u32)? != 0,
        )
    }
    pub fn source(
        &self,
        content: &Content,
        loc: &Localisation,
        recorded_language: &str,
        reference: u64,
    ) -> Text {
        if self.value(REFERENCES, 2)? as u64 != reference {
            return Err("source ship name reference differs from raid".into());
        }
        if self.value(NAME, SOURCE_SHIP_RESOLVED)? == 0 {
            return Ok(String::new());
        }
        let rebuild = |reason: String| {
            self.member(
                content,
                SOURCE_NAME,
                SOURCE_NAME_GROUP,
                SOURCE_CUSTOM_NAME,
                1,
            )
            .map_err(|rebuild| format!("{reason}; its naming operands: {rebuild}"))
        };
        if let Ok(code) = self.value(SOURCE_CACHED_NAME, u32::MAX)
            && code < 0
        {
            return rebuild(format!(
                "raid source ship retained display name was not recorded: {}",
                wing_name_error(code)
            ));
        }
        let cached = match self.bytes(SOURCE_CACHED_NAME) {
            Ok(Some(cached)) => cached,
            Ok(None) => {
                return self.member(
                    content,
                    SOURCE_NAME,
                    SOURCE_NAME_GROUP,
                    SOURCE_CUSTOM_NAME,
                    1,
                );
            }
            Err(reason) => {
                return rebuild(format!("raid source ship retained display name: {reason}"));
            }
        };
        let literal = self.value(SOURCE_NAME, member::FLAG_B as u32)? == 0
            && self
                .string(SOURCE_CUSTOM_NAME)?
                .is_some_and(|custom| custom.as_bytes() == cached);
        if literal {
            return String::from_utf8(cached)
                .map_err(|_| "raid source ship name is not UTF-8".into());
        }
        dashboard_text::scripted_text::stored_text(
            loc,
            recorded_language,
            &cached,
            "raid source ship name",
        )
        .or_else(rebuild)
    }
    pub fn source_air_base_kind(&self) -> Result<i64, String> {
        self.value(NAME, SOURCE_AIR_BASE_KIND)
    }
}
