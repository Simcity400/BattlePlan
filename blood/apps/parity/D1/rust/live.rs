//! The design source read while the app runs: the two files as they are, and with one thing changed at a time.
use crate::{Random, bits};
use scene_marks::Key;
use scene_style::*;
use std::fmt::Write as _;

/// Where every value lies, and every member of a table with the comma that goes with it.
#[derive(Default)]
struct Spans { values: Vec<(usize, usize)>, members: Vec<(usize, usize)>, tables: Vec<usize> }
fn space(t: &[u8], mut i: usize) -> usize { while t[i].is_ascii_whitespace() { i += 1; } i }
fn value(t: &[u8], at: usize, out: &mut Spans) -> usize {
    let start = space(t, at);
    let mut i = start;
    match t[i] {
        b'{' | b'[' => {
            let table = t[i] == b'{';
            if table { out.tables.push(i + 1); }
            i = space(t, i + 1);
            let mut before = None;
            while t[i] != b'}' && t[i] != b']' {
                let from = i;
                if table { i = space(t, string(t, i)) + 1; }
                i = space(t, value(t, i, out));
                let comma = t[i] == b',';
                if table { out.members.push(if comma { (from, i + 1) } else { (before.unwrap_or(from), i) }); }
                before = Some(i);
                if comma { i = space(t, i + 1); }
            }
            i += 1;
        }
        b'"' => i = string(t, i),
        _ => while !matches!(t[i], b',' | b'}' | b']') && !t[i].is_ascii_whitespace() { i += 1; },
    }
    out.values.push((start, i));
    i
}
fn string(t: &[u8], mut i: usize) -> usize { i += 1; while t[i] != b'"' { i += if t[i] == b'\\' { 2 } else { 1 }; } i + 1 }

fn answer(tokens: &str, styles: &str, whole: bool) -> String {
    let design = match live::read(tokens, styles) { Ok(d) => d, Err(why) => return format!("refused: {why}") };
    let mut out = format!("{:?} ", design.stale());
    live::install(Box::new(design));
    let mut shown = |text: String| if whole { out += &text; out.push(' '); } else { write!(out, "{:016x} ", Key::of(text.as_str()).0).unwrap() };
    for mode in [Mode::Dark, Mode::Light] {
        let tokens = Tokens::resolve(Theme::built_in(mode), Scale::new(1.25).unwrap());
        shown(format!("{:?}", tokens.styles()));
        shown(format!("{tokens:?}"));
        shown(format!("{:?}", Theme::built_in(mode)));
        shown(bits(tokens.motion.settle.progress(0.05)));
    }
    shown(format!("{:?}", BuiltInTheme::all()));
    out
}

pub fn cases(tokens: &str, styles: &str) -> String {
    let mut out = String::new();
    let r = &mut Random(2026);
    writeln!(out, "as it is\t0\t0\t0\t\t{}", answer(tokens, styles, true)).unwrap();
    let files = [tokens, styles];
    let spans = files.map(|f| { let mut s = Spans::default(); value(f.as_bytes(), 0, &mut s); s });
    for case in 0..2600 {
        let file = usize::from(case % 5 == 4);
        let (text, spans) = (files[file], &spans[file]);
        let (from, to, new) = match r.below(12) {
            0 => { let (a, b) = r.pick(&spans.members); (a, b, String::new()) }
            1 => { let a = r.pick(&spans.tables); (a, a, "\"brandNew\": 1, ".to_owned()) }
            _ => {
                let (a, b) = r.pick(&spans.values);
                let old = &text[a..b];
                let new = if r.below(9) == 0 { r.pick(&["null", "[]", "{}", "true", "\"round\""]).to_owned() } else if old.starts_with('"') {
                    if r.below(3) == 0 { let (c, d) = r.pick(&spans.values); text[c..d].to_owned() } else { r.pick(&["\"\"", "\"#123456\"", "\"=accent\"", "\"=text-primary/0.5\"", "\"=text-primary\"", "\"=sequential.3\"", "\"=diverging.9\"", "\"=glow/1.5\"", "\"rgba(1,2,300,0.5)\"", "\"rgba(12, 200,3,0.5)\"", "\"none\"", "7", "\"calm\"", "\"hue\"", "\"0 2px 4px =shadow\"", "\"1 2 3 4 rgba(0,0,0,0.5), 0 1 2 #000000\"", "\"cubic-bezier(0.1, 0.2, 0.3)\"", "\"-0.03em\"", "\"accent\""]).to_owned() }
                } else if let Ok(n) = old.parse::<f64>() { match r.below(8) { 0 => "1e39".to_owned(), k => format!("{}", [0.0, -1.0, n * 1.1, n + 1.0, 0.5, 70000.0, 3.0][k as usize - 1]) } } else { r.pick(&["true", "false", "1", "\"x\""]).to_owned() };
                (a, b, new)
            }
        };
        let changed = format!("{}{new}{}", &text[..from], &text[to..]);
        // A table of a hundred lines would hide the case.
        if new.contains('\n') || new.contains('\t') { continue; }
        let answer = if file == 0 { answer(&changed, styles, false) } else { answer(tokens, &changed, false) };
        writeln!(out, "changed\t{file}\t{from}\t{to}\t{new}\t{answer}").unwrap();
    }
    out
}
