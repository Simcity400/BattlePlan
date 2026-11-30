use crate::model::{DeltaError, Model};
use crate::model::cell::RowKey;
use crate::model::codec::{Codec, CodecError, Reader, Writer};
use crate::value::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub key: RowKey,
    pub points: Vec<(i32, Value)>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Series {
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SeriesDelta {
    pub replaced: Vec<Line>,
    pub appended: Vec<(RowKey, Vec<(i32, Value)>)>,
    pub order: Option<Vec<RowKey>>,
}

impl Series {
    pub fn line(&self, key: &RowKey) -> Option<&Line> {
        self.lines.iter().find(|l| &l.key == key)
    }
}

impl Model for Series {
    type Delta = SeriesDelta;

    fn diff(&self, next: &Self) -> SeriesDelta {
        let mut d = SeriesDelta::default();
        for l in &next.lines {
            match self.line(&l.key) {
                Some(old) if l.points.starts_with(&old.points) => {
                    if l.points.len() > old.points.len() {
                        d.appended.push((l.key.clone(), l.points[old.points.len()..].to_vec()));
                    }
                }
                _ => d.replaced.push(l.clone()),
            }
        }
        let same = self.lines.len() == next.lines.len() && self.lines.iter().zip(&next.lines).all(|(a, b)| a.key == b.key);
        if !same {
            d.order = Some(next.lines.iter().map(|l| l.key.clone()).collect());
        }
        d
    }

    fn apply(&mut self, d: &SeriesDelta) -> Result<(), DeltaError> {
        for l in &d.replaced {
            match self.lines.iter_mut().find(|x| x.key == l.key) {
                Some(x) => *x = l.clone(),
                None => self.lines.push(l.clone()),
            }
        }
        for (key, points) in &d.appended {
            if let Some(x) = self.lines.iter_mut().find(|x| &x.key == key) {
                x.points.extend(points.iter().cloned());
            }
        }
        if let Some(order) = &d.order {
            let mut old = std::mem::take(&mut self.lines);
            for key in order {
                if let Some(i) = old.iter().position(|l| &l.key == key) {
                    self.lines.push(old.swap_remove(i));
                }
            }
        }
        Ok(())
    }
}

fn points(w: &mut Writer, p: &[(i32, Value)]) {
    w.list(p, |w, (h, v)| {
        w.i64(i64::from(*h));
        v.encode(w);
    });
}

fn read_points(r: &mut Reader<'_>) -> Result<Vec<(i32, Value)>, CodecError> {
    r.list(|r| {
        let h = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        Ok((h, Value::decode(r)?))
    })
}

impl Codec for Line {
    fn encode(&self, w: &mut Writer) {
        self.key.encode(w);
        points(w, &self.points);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let key = RowKey::decode(r)?;
        Ok(Line { key, points: read_points(r)? })
    }
}

impl Codec for Series {
    fn encode(&self, w: &mut Writer) {
        w.list(&self.lines, |w, l| l.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Series { lines: r.list(Line::decode)? })
    }
}

impl Codec for SeriesDelta {
    fn encode(&self, w: &mut Writer) {
        w.list(&self.replaced, |w, l| l.encode(w));
        w.list(&self.appended, |w, (k, p)| {
            k.encode(w);
            points(w, p);
        });
        w.opt(&self.order, |w, o| w.list(o, |w, k| k.encode(w)));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let replaced = r.list(Line::decode)?;
        let appended = r.list(|r| Ok((RowKey::decode(r)?, read_points(r)?)))?;
        let order = r.opt(|r| r.list(RowKey::decode))?;
        Ok(SeriesDelta { replaced, appended, order })
    }
}
