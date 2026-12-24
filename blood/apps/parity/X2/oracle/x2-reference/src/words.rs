use std::fmt::Write as _;

use app_base::x2::{bits, escaped};
use app_ui::menu::layout::{Text, mono_lines};
use scene_marks::TextMeasure;
use scene_style::{Mode, Scale, Theme, Tokens, TypeRole};

use crate::boxes::Ruled;
use crate::random::Random;

pub fn words(r: &mut Random, count: usize, out: &mut String) {
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let text = Text { tokens: &tokens, measure: &Ruled };
    for _ in 0..count {
        let words = r.text(12);
        let room = 1.0 + r.length(260.0);
        let role = *r.pick(&[TypeRole::Body, TypeRole::Label]);
        let style = tokens.type_scale.get(role);
        let kind = r.below(5);
        let _ = writeln!(out, "w {kind} {} {} {}", bits(style.size), bits(room), escaped(&words));
        let lines: Vec<String> = match kind {
            0 | 1 => text.wrap(&words, role, room, [usize::MAX, 2][r.below(1) + kind], kind == 1),
            2 => text.path_lines(&words, role, room).into_iter().map(str::to_owned).collect(),
            _ => mono_lines(&words, kind == 3, room, &|line| Ruled.width(line, &style).ceil()),
        };
        for line in lines {
            let _ = writeln!(out, "> {}", escaped(&line));
        }
    }
}

pub fn reasons(r: &mut Random, count: usize, out: &mut String) {
    const PIECES: [&str; 22] = ["Windows", "denied", "access", "The", "file is gone", ".", "!", "?", ": ", "os error 5", "(", ")", "C:\\x", "a/b", "reader.rs", "3.5", "\n", "  ", "Über", "den Rand", "É", "[2]"];
    for _ in 0..count {
        let mut told = String::new();
        for _ in 0..r.below(9) {
            told.push_str(*r.pick(&PIECES));
            if r.one_in(2) {
                told.push(' ');
            }
        }
        let action = *r.pick(&["", " ", "Try Again", " Browse "]);
        let shown = chrome_controls::status::failure("Title", action, &told);
        let _ = writeln!(out, "u {}\nx {}", escaped(action), escaped(&told));
        let said = |part: Option<&str>| part.map_or_else(|| "-".to_owned(), escaped);
        let _ = writeln!(out, "> action {}\n> reason {}\n> details {}", said(shown.action), said(shown.reason), said(shown.details));
    }
}
