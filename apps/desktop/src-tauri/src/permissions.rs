//! Checks that the three lists of commands agree. A command that is missing from one of them fails
//! only when the UI calls it.

use std::collections::BTreeSet;

/// The text between `start` and the next `end`.
fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let (_, rest) = text.split_once(start).unwrap();
    rest.split_once(end).unwrap().0
}

/// The names in a list that is separated by commas.
fn names(list: &str) -> BTreeSet<String> {
    list.split(',')
        .map(|name| name.trim().trim_matches('"').to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

#[test]
fn every_command_has_a_permission_and_a_handler() {
    let handled = names(between(include_str!("main.rs"), "generate_handler![", "]"));
    let declared = names(between(include_str!("../build.rs"), ".commands(&[", "]"));
    let capability: serde_json::Value =
        serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    let allowed: BTreeSet<_> = capability["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|permission| permission.as_str().unwrap().to_owned())
        .collect();

    assert_eq!(declared, handled, "build.rs and main.rs differ");
    let expected: BTreeSet<_> = handled
        .iter()
        .map(|name| format!("allow-{}", name.replace('_', "-")))
        .collect();
    assert_eq!(
        allowed, expected,
        "capabilities/main.json and main.rs differ"
    );
}
