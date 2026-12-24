#[path = "p.rs"]
mod p;
use p::Draws;
#[path = "reference_axis.rs"]
mod axis;
#[path = "reference_body.rs"]
mod body;
#[path = "reference_fit.rs"]
mod fit;
#[path = "reference_lists.rs"]
mod lists;
#[path = "reference_marks.rs"]
mod marks;
#[path = "reference_moves.rs"]
mod moves;
#[path = "reference_series.rs"]
mod series;
#[path = "reference_value.rs"]
mod value;
#[path = "reference_widgets.rs"]
mod widgets;
#[path = "reference_words.rs"]
mod words;

fn main() {
    widget_frame::install();
    let given: Vec<String> = std::env::args().skip(1).collect();
    let (dir, wanted) = given.split_first().expect("a folder");
    let parts: [(&str, fn(&mut Draws, &mut String)); 33] = [
        ("numbers", value::numbers),
        ("figures", value::figures),
        ("order", value::order),
        ("formats", value::formats),
        ("shares", value::shares),
        ("written", value::written),
        ("dates", value::dates),
        ("body", body::body),
        ("series", series::series),
        ("frame", words::frame),
        ("drills", words::drills),
        ("cards", words::cards),
        ("fits", fit::fits),
        ("colours", fit::colours),
        ("legends", fit::legends),
        ("rooms", axis::rooms),
        ("axes", axis::axis),
        ("icons", marks::icon_marks),
        ("pictures", marks::pictures),
        ("signs", marks::signs),
        ("legend-marks", marks::legend_marks),
        ("states", marks::state_marks),
        ("date-marks", marks::date_marks),
        ("ticks", marks::ticks),
        ("headers", marks::header_marks),
        ("feet", marks::foot_marks),
        ("tracks", lists::tracks),
        ("scrolls", lists::scrolls),
        ("lists", lists::lists),
        ("choices", lists::choice_marks),
        ("projections", lists::projections),
        ("moves", moves::moves),
        ("widgets", widgets::widgets),
    ];
    for (name, make) in parts {
        if !wanted.is_empty() && !wanted.iter().any(|w| w == name) {
            continue;
        }
        let (mut draws, mut out) = (Draws::new(name), String::new());
        make(&mut draws, &mut out);
        let bytes: Vec<u8> = draws.log.iter().flat_map(|value| value.to_le_bytes()).collect();
        std::fs::write(format!("{dir}/{name}.draws"), bytes).unwrap();
        println!("{name}: {} lines", out.lines().count());
        std::fs::write(format!("{dir}/{name}.rust"), out).unwrap();
    }
}
