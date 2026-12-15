use dataset::Names;
use dataset::fold::{self, Holders, In};
use dataset::rows::reason;
use replay_data::rows::TableId;
use widget_data::{Art, Fixed, Reason, Text, TextValue, Value};

pub const NAME_FIELDS: [&str; 2] = ["name", "name_key"];
pub const ICON_FIELDS: [&str; 3] = ["priority_unit", "priority_unit_name", "custom_icon"];

pub const NO_TEMPLATE: &str = "The division's template is not recorded at this hour";
const UNNAMED: &str = "The recording holds no name for this division's template";

pub fn counter(priority_unit: i64, unit: &[u8], custom: i64) -> Option<Art> {
    if priority_unit == 0 {
        return None;
    }
    let unit = std::str::from_utf8(unit).ok().filter(|u| !u.is_empty());
    if let Some(index) = dataset::art::custom_icon_index(custom) {
        return Some(dataset::art::template(index, unit, unit.unwrap_or("custom")));
    }
    unit.map(|unit| dataset::art::unit(unit, unit))
}

pub fn name(names: &Names, tag: Option<&str>, name: Option<&[u8]>, key: Option<&[u8]>) -> TextValue {
    let text = |bytes: &[u8]| std::str::from_utf8(bytes).ok().filter(|t| !t.is_empty()).map(str::to_owned);
    match (name.and_then(text), key.and_then(text)) {
        (Some(name), _) => TextValue::from_option(Some(&name), reason(UNNAMED)),
        (None, Some(key)) => match tag {
            Some(tag) => names.text(&game_model::country_keys::chosen(tag, &key, |qualified| matches!(names.get(qualified), Ok(Some(_))))),
            None => names.text(&key),
        },
        (None, None) => TextValue::NotRecorded(reason(UNNAMED)),
    }
}

pub fn tag(holders: &Holders, slot: u32) -> Option<&str> {
    match holders.holding().holder(slot)? {
        fold::Holder::One { tag, .. } => Some(tag),
        fold::Holder::Many(_) => None,
    }
}

pub fn literal(lexical: &In<'_>, column: usize, token: u32) -> Result<String, String> {
    if !lexical.complete() {
        return Err(lexical.refusal().to_string());
    }
    spelled(lexical.find(u128::from(token)).and_then(|slot| lexical.text(column, slot)))
}

pub fn spelled(literal: Option<&[u8]>) -> Result<String, String> {
    let literal = literal.map(|bytes| bytes.split(|&b| b == 0).next().unwrap_or_default()).filter(|bytes| !bytes.is_empty());
    let literal = literal.ok_or_else(|| "A name this template uses was not recorded".to_owned())?;
    std::str::from_utf8(literal).map(str::to_owned).map_err(|_| "A name this template uses could not be read from the recording".to_owned())
}

pub fn share(part: Option<i64>, whole: Option<i64>, why: Reason) -> Value {
    match (part, whole) {
        (Some(part), Some(whole)) if whole > 0 => {
            let part = i128::from(part.clamp(0, whole));
            Fixed::new(part * 10_000_000 / i128::from(whole), 5).map_or_else(|_| Value::NotRecorded(why), Value::known)
        }
        _ => Value::NotRecorded(why),
    }
}

pub fn items(raw: Option<i64>, why: Reason) -> Value {
    raw.map_or_else(|| Value::NotRecorded(why), |raw| Value::known(Fixed::integer(i128::from(raw / 100_000))))
}

pub fn items_short(raw: Option<i64>, why: Reason) -> Value {
    raw.map_or_else(|| Value::NotRecorded(why), |raw| Value::known(Fixed::integer(i128::from(raw).div_euclid(100_000) + i128::from(raw.rem_euclid(100_000) != 0))))
}

pub fn count(value: Option<i64>, why: Reason) -> Value {
    value.map_or_else(|| Value::NotRecorded(why), |n| Value::known(Fixed::integer(i128::from(n))))
}

pub fn partial(value: Value, why: Option<&str>) -> Value {
    match (value, why) {
        (Value::Known(v), Some(why)) => Value::partial(v.get(), reason(why), widget_data::Bound::Partial),
        (Value::Zero, Some(why)) => Value::partial(Fixed::ZERO, reason(why), widget_data::Bound::Partial),
        (value, _) => value,
    }
}

pub fn known(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(UNNAMED)), TextValue::Known)
}

pub struct Look {
    name: [usize; 2],
    icon: [usize; 3],
}

impl Default for Look {
    fn default() -> Self {
        Self { name: NAME_FIELDS.map(|f| fold::column(TableId::DivisionTemplates, f)), icon: ICON_FIELDS.map(|f| fold::column(TableId::DivisionTemplateIcons, f)) }
    }
}

impl Look {
    pub fn name(&self, names: &Names, tag: Option<&str>, templates: &In<'_>, template: u64) -> TextValue {
        match templates.find(u128::from(template)) {
            Some(slot) if templates.complete() => name(names, tag, templates.text(self.name[0], slot), templates.text(self.name[1], slot)),
            None if templates.complete() => TextValue::NotRecorded(reason(NO_TEMPLATE)),
            _ => TextValue::NotRecorded(reason(&templates.refused("The division's template is"))),
        }
    }

    pub fn counter(&self, icons: &In<'_>, template: u64) -> Option<Art> {
        let slot = icons.find(u128::from(template)).filter(|_| icons.complete())?;
        counter(icons.number(self.icon[0], slot).unwrap_or(0), icons.text(self.icon[1], slot).unwrap_or_default(), icons.number(self.icon[2], slot).unwrap_or(-1))
    }
}
