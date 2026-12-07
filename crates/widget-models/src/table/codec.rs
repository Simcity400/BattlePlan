use std::sync::Arc;

use widget_data::model::{Codec, CodecError, Reader, Writer};
use widget_data::Text;

pub fn tag<T: PartialEq>(all: &[T], v: &T) -> u8 {
    all.iter().position(|x| x == v).and_then(|i| u8::try_from(i).ok()).unwrap_or(u8::MAX)
}

pub fn pick<T: Clone>(all: &[T], tag: u8) -> Result<T, CodecError> {
    all.get(usize::from(tag)).cloned().ok_or(CodecError::BadTag(tag))
}

pub fn put_tag<T: PartialEq>(w: &mut Writer, all: &[T], v: &T) {
    w.u8(tag(all, v));
}

pub fn read_tag<T: Clone>(r: &mut Reader<'_>, all: &[T]) -> Result<T, CodecError> {
    let t = r.u8()?;
    pick(all, t)
}

pub fn opt_str(w: &mut Writer, v: &Option<Arc<str>>) {
    w.opt(v, |w, s| w.str(s));
}

pub fn read_opt_str(r: &mut Reader<'_>) -> Result<Option<Arc<str>>, CodecError> {
    r.opt(Reader::str)
}

pub fn text(w: &mut Writer, t: &Text) {
    w.str(t.as_str());
}

pub fn read_text(r: &mut Reader<'_>) -> Result<Text, CodecError> {
    Text::new(r.str()?).map_err(|_| CodecError::BadText)
}

pub fn opt_text(w: &mut Writer, t: &Option<Text>) {
    w.opt(t, text);
}

pub fn read_opt_text(r: &mut Reader<'_>) -> Result<Option<Text>, CodecError> {
    r.opt(read_text)
}

pub fn i32_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

pub fn u32_of(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

pub fn u16_of(r: &mut Reader<'_>) -> Result<u16, CodecError> {
    u16::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

pub fn put_i32(w: &mut Writer, v: i32) {
    w.i64(i64::from(v));
}

pub fn put_u32(w: &mut Writer, v: u32) {
    w.u64(u64::from(v));
}

pub fn put_u16(w: &mut Writer, v: u16) {
    w.u64(u64::from(v));
}

pub fn list<T: Codec>(w: &mut Writer, v: &[T]) {
    w.list(v, |w, x| x.encode(w));
}

pub fn read_list<T: Codec>(r: &mut Reader<'_>) -> Result<Vec<T>, CodecError> {
    r.list(T::decode)
}

pub fn arc_list<T: Codec>(r: &mut Reader<'_>) -> Result<Arc<[T]>, CodecError> {
    Ok(read_list(r)?.into())
}
