use std::sync::Arc;
use widget_core::model::Paint;
use widget_core::value::Reason;
use widget_core::{Art, Fixed, Format, TextValue, Value};

#[derive(Default)]
pub struct Given {
    pub text: String,
}
impl Given {
    pub fn word(&mut self, word: &str) {
        self.text.push_str(&word.replace('\\', "\\\\").replace('\n', "\\n"));
        self.text.push('\n');
    }
    pub fn int(&mut self, n: impl Into<i128>) {
        self.word(&n.into().to_string());
    }
    pub fn len(&mut self, n: usize) {
        self.word(&n.to_string());
    }
    pub fn flag(&mut self, on: bool) {
        self.word(if on { "y" } else { "n" });
    }
    pub fn float(&mut self, x: f32) {
        self.word(&x.to_bits().to_string());
    }
    pub fn maybe<T>(&mut self, x: Option<T>, put: impl FnOnce(&mut Self, T)) {
        self.flag(x.is_some());
        if let Some(x) = x {
            put(self, x);
        }
    }
    pub fn all<T>(&mut self, xs: impl IntoIterator<Item = T>, mut put: impl FnMut(&mut Self, T)) {
        let xs: Vec<T> = xs.into_iter().collect();
        self.len(xs.len());
        for x in xs {
            put(self, x);
        }
    }
    pub fn text_of(&mut self, x: Option<&str>) {
        self.maybe(x, |g, x| g.word(x));
    }
    fn reason(&mut self, r: &Reason) {
        self.word(r.as_str());
    }
    pub fn fixed(&mut self, x: Fixed) {
        self.int(x.units());
        self.int(x.scale());
    }
    pub fn value(&mut self, v: &Value) {
        match v {
            Value::NotRecorded(r) => { self.word("N"); self.reason(r) }
            Value::NotApplicable(r) => { self.word("A"); self.reason(r) }
            Value::Pending(r) => { self.word("W"); self.reason(r) }
            Value::Partial { value, reason, bound } => {
                self.word(if matches!(bound, widget_core::Bound::AtLeast) { "L" } else { "P" });
                self.fixed(*value);
                self.reason(reason);
            }
            _ => { self.word("K"); self.fixed(v.measured().unwrap_or(Fixed::ZERO)) }
        }
    }
    pub fn name(&mut self, v: &TextValue) {
        match v {
            TextValue::Known(t) => { self.word("K"); self.word(t.as_str()) }
            TextValue::Partial { text, reason, bound } => {
                self.word(if matches!(bound, widget_core::Bound::AtLeast) { "L" } else { "P" });
                self.word(text.as_str());
                self.reason(reason);
            }
            TextValue::NotRecorded(r) => { self.word("N"); self.reason(r) }
            TextValue::NotApplicable(r) => { self.word("A"); self.reason(r) }
            TextValue::Pending(r) => { self.word("W"); self.reason(r) }
        }
    }
    pub fn format(&mut self, f: &Format) {
        match f {
            Format::Number(n) => {
                self.word("Number");
                self.int(n.decimals);
                self.flag(n.fixed);
                self.flag(n.signed);
                self.word(&format!("{:?}", n.percent));
                self.text_of(n.unit.as_deref());
            }
            Format::RecordedPercent(n) => { self.word("RecordedPercent"); self.int(*n) }
            f => self.word(&format!("{f:?}")),
        }
    }
    pub fn art(&mut self, a: &Art) {
        self.word(&a.handle);
        self.word(&a.short);
    }
    pub fn paint(&mut self, p: Paint) {
        match p {
            Paint::Recorded(c) => { self.word("R"); self.int(c.0) }
            Paint::Series(n) => { self.word("S"); self.int(n) }
            _ => panic!("no role is drawn"),
        }
    }
    pub fn tone(&mut self, tone: widget_core::Tone) {
        self.word(&format!("{tone:?}"));
    }
}
pub fn arc(s: &str) -> Arc<str> {
    Arc::from(s)
}
pub fn reason(s: &str) -> Reason {
    Reason::new(s).unwrap()
}
impl Given {
    fn opened(&mut self, i: &widget_core::drill::Into) {
        self.all(i.ids.iter(), |g, x| g.word(x));
        self.word(&i.name);
        self.word(&i.title);
    }
    pub fn drill(&mut self, x: &widget_core::drill::Drillable) {
        self.all(x.trail.iter(), Given::opened);
        self.all(x.parts.iter(), |g, (k, i)| { g.word(k); g.opened(i) });
    }
}
