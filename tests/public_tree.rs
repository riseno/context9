//! Nothing that belongs to one machine or one person is tracked: `scripts/public-scan.sh`.

use std::fs;
use std::path::Path;
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// The script's exit code and what it printed, run in `dir`.
fn scan(dir: &Path, mode: &str) -> (Option<i32>, String) {
    let output = Command::new(Path::new(ROOT).join("scripts/public-scan.sh"))
        .arg(mode)
        .current_dir(dir)
        .output()
        .unwrap();
    let mut printed = String::from_utf8(output.stdout).unwrap();
    printed.push_str(&String::from_utf8(output.stderr).unwrap());
    (output.status.code(), printed)
}

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(done.success(), "git {args:?}");
}

#[test]
fn the_tree_has_nothing_internal() {
    assert_eq!(scan(Path::new(ROOT), "--tree"), (Some(0), String::new()));
}

#[test]
fn the_scan_catches_each_form() {
    let planted = [
        ("cd /Users/someone/code", "/Users/"),
        ("ls /Volumes/disk", "/Volumes/"),
        ("in /private/tmp", "/private/tmp"),
        ("see ~/.claude", "~/.claude"),
        ("http://127.0.0.1:8091/mcp", "127.0.0.1:8091"),
        ("http://localhost:8091", "localhost:8091"),
        ("the worktree workspace", "worktree"),
        ("an agent-tool worktree", "agent-tool"),
        ("examplecorp", "examplecorp"),
        ("by ryanchan", "ryanchan"),
        ("Ryan Chan wrote it", "Ryan Chan"),
        ("$TOOL_CHAT_DIR", "TOOL_CHAT_DIR"),
        ("cd ~/Repositories/x", "~/Repositories"),
        ("cat ~/secrets/key", "~/secrets"),
        ("ssh -i $HOME/.ssh/id", "$HOME/.ssh"),
        ("the T9 drive", "T9"),
        ("the demo stack", "demo stack"),
        ("in Taiwan", "Taiwan"),
        ("100 TWD", "TWD"),
        ("cat ~/app/.env.production", "~/app/.env.production"),
        ("mail someone@corp.io", "someone@corp.io"),
    ];
    let harmless = "deploy/.env.production git@github.com:o/r https://u:p@host.io a@example.com \
                    b@c.invalid sha512-ab+T9+cd orchestrate (T9) 127.0.0.1:8000\n";
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q"]);
    fs::write(dir.join("notes.md"), harmless).unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "clean"]);
    assert_eq!(scan(dir, "--tree"), (Some(0), String::new()));

    let lines: String = planted.iter().map(|(line, _)| format!("{line}\n")).collect();
    fs::write(dir.join("notes.md"), format!("{harmless}{lines}")).unwrap();
    let expected: String = (2..)
        .zip(&planted)
        .map(|(number, (_, found))| format!("notes.md:{number}: {found}\n"))
        .collect();
    for mode in ["--tree", "--diff"] {
        assert_eq!(scan(dir, mode), (Some(1), expected.clone()), "{mode}");
    }
}

#[test]
fn the_allowlist_is_small_and_explained() {
    let allow = fs::read_to_string(Path::new(ROOT).join("scripts/public-scan.allow")).unwrap();
    assert!(allow.lines().count() <= 15);
    for line in allow.lines() {
        let reason = line.split_once('#').map(|(_, reason)| reason.trim());
        assert!(reason.is_some_and(|reason| !reason.is_empty()), "{line}");
    }
}
