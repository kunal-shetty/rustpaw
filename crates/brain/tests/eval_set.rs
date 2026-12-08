//! The 50-command test set, checked offline: every command must take the expected route
//! (the keyword parser, or the model). The full routing table is an insta snapshot, so any
//! change to the parser that moves a command shows up in review.

use serde::Deserialize;

#[derive(Deserialize)]
struct Set {
    case: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    text: String,
    expect: String,
}

fn load() -> Vec<Case> {
    let s = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/eval/commands.toml")).unwrap();
    toml::from_str::<Set>(&s).unwrap().case
}

fn route(text: &str) -> String {
    match brain::local::parse(text) {
        Some(l) => format!("local:{}", l.kind()),
        None => "model".into(),
    }
}

#[test]
fn has_fifty_commands() {
    assert_eq!(load().len(), 50);
}

#[test]
fn every_command_takes_its_route() {
    let mut wrong = Vec::new();
    for c in load() {
        let got = route(&c.text);
        let want_local = c.expect.starts_with("local:");
        let ok = if want_local { got == c.expect } else { got == "model" };
        if !ok {
            wrong.push(format!("{:?}: expected {}, routed {}", c.text, c.expect, got));
        }
    }
    assert!(wrong.is_empty(), "misrouted:\n{}", wrong.join("\n"));
}

#[test]
fn expected_tools_exist() {
    let names = brain::tools::tool_names();
    for c in load() {
        if let Some(tools) = c.expect.strip_prefix("tool:") {
            for t in tools.split('|') {
                assert!(names.contains(&t.to_string()), "{t} (in {:?}) is not a tool", c.text);
            }
        }
    }
}

#[test]
fn routing_table_snapshot() {
    let table: Vec<String> = load().iter().map(|c| format!("{:<62} {}", c.text, route(&c.text))).collect();
    insta::assert_snapshot!(table.join("\n"));
}
