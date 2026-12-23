
// What follows is apps/parity/G2/oracle/entry.rs: the programs around the updater's own files.
#[path = "agent.rs"]
mod oracle_agent;
mod reach;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let word = |at: usize| words.get(at).map(String::as_str).unwrap_or_default();
    match word(0) {
        "cases" => oracle_agent::cases(word(1), word(2)),
        "whole" => oracle_agent::whole(word(1)),
        "mcp" => oracle_agent::mcp(words[1..].to_vec()),
        "serve" => oracle_agent::serve(word(1), word(2).parse().unwrap()),
        "ask" => oracle_agent::ask(word(1), word(2)),
        "endpoint" => oracle_agent::endpoint(word(1), &words[2..]),
        "folders" => oracle_agent::folders(word(1), &words[2..]),
        "place" => oracle_agent::place(),
        other => panic!("g2-oracle has no command {other}"),
    }
}
