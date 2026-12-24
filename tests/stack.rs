//! The processes the stack starts: a queued index run needs a worker on its queue, the operator's
//! or the on-demand one, and the refresh needs the scheduler.

use std::fs;

use app::workflows::ONDEMAND_QUEUE;

fn read(path: &str) -> String {
    fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
        .unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The `queue = "…"` of the index workflow's `#[workflow(..)]` attribute.
fn workflow_queue() -> String {
    let source = read("src/workflows/index_library_version.rs");
    let attribute = source
        .lines()
        .find(|line| line.trim_start().starts_with("#[workflow("))
        .expect("the #[workflow(..)] attribute");
    let after = attribute.split("queue = \"").nth(1).expect("a queue in the attribute");
    after[..after.find('"').unwrap()].to_owned()
}

#[test]
fn workers_listen_to_both_index_queues() {
    for queue in [workflow_queue().as_str(), ONDEMAND_QUEUE] {
        for path in ["scripts/stack.sh", "compose.yaml"] {
            let text = read(path);
            let listens = text.lines().filter(|line| line.contains("queue:work")).any(|line| {
                line.split("--queue=")
                    .nth(1)
                    .and_then(|list| list.split(|c: char| c.is_whitespace() || c == '"' || c == ']').next())
                    .is_some_and(|list| list.split(',').any(|name| name == queue))
            });
            assert!(listens, "{path} starts no worker on the `{queue}` queue");
        }
    }
}

#[test]
fn scheduler_runs_in_both() {
    for path in ["scripts/stack.sh", "compose.yaml"] {
        assert!(read(path).contains("schedule:work"), "{path} starts no scheduler");
    }
}
