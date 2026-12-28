#[path = "agent.rs"]
mod oracle_agent;
mod reach;
#[path = "update.rs"]
mod oracle_update;
#[cfg(windows)]
#[path = "oracle_windows.rs"]
mod oracle_windows;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let word = |at: usize| words.get(at).map(String::as_str).unwrap_or_default();
    match word(0) {
        "cases" => oracle_agent::cases(word(1), word(2)),
        "whole" => oracle_agent::whole(word(1)),
        "mcp" => oracle_agent::mcp(words[1..].to_vec()),
        "serve" => oracle_agent::serve(word(1), word(2).parse().unwrap()),
        "hosts" => oracle_agent::hosts(word(1)),
        "ask" => oracle_agent::ask(word(1), word(2)),
        "endpoint" => oracle_agent::endpoint(word(1), &words[2..]),
        "folders" => oracle_agent::folders(word(1), &words[2..]),
        "place" => oracle_agent::place(),
        "pipe" => oracle_agent::pipe(word(1), word(2), word(3)),
        "update" => oracle_update::cases(word(1), word(2)),
        "updates" => oracle_update::updates(word(1), &words[2..], false),
        "polls" => oracle_update::updates(word(1), &words[2..], true),
        "texts" => oracle_update::texts(),
        #[cfg(windows)]
        "stage" => oracle_update::stage(word(1), word(2), word(3)),
        #[cfg(windows)]
        "control" => oracle_update::control(word(1), word(2)),
        #[cfg(windows)]
        "query" => oracle_update::query(word(1)),
        #[cfg(windows)]
        "session" => oracle_windows::session(word(1)),
        #[cfg(windows)]
        "saving" => oracle_windows::saving(word(1), word(2), &words[3..]),
        other => panic!("g2-oracle has no command {other}"),
    }
}
