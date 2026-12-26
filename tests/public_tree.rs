//! Nothing that belongs to one machine or one person is tracked (`scripts/public-scan.sh`), and
//! no secret is in the history (`scripts/history-scan.sh`).

use std::fs;
use std::path::Path;
use std::process::Command;

#[path = "support/isolated.rs"]
mod isolated;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// The script's exit code and what it printed, run in `dir`.
fn scan(dir: &Path, mode: &str) -> (Option<i32>, String) {
    let output = isolated::command(Path::new(ROOT).join("scripts/public-scan.sh"))
        .arg(mode)
        .current_dir(dir)
        .output()
        .unwrap();
    let mut printed = String::from_utf8(output.stdout).unwrap();
    printed.push_str(&String::from_utf8(output.stderr).unwrap());
    (output.status.code(), printed)
}

fn git(dir: &Path, args: &[&str]) {
    let done = isolated::command("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "core.hooksPath=/dev/null"])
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
        (r"C:\Users\someone", r"\Users\"),
        (r#""C:\\Users\\someone""#, r"\\Users\\"),
        (r#""\/Users\/someone""#, r"\/Users\/"),
        ("cd /home/someone/code", "/home/someone/"),
        (r#""\/home\/someone\/code""#, r"\/home\/someone\/"),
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
fn history_scan_script_exits_nonzero_on_a_planted_secret() {
    if Command::new("gitleaks").arg("version").output().is_err() {
        eprintln!("gitleaks is not installed: scripts/history-scan.sh is not checked");
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    let out = temp.path().join("out");
    fs::create_dir(&repo).unwrap();
    // The exit code, and everything it printed and reported.
    let history_scan = || {
        let output = isolated::command(Path::new(ROOT).join("scripts/history-scan.sh"))
            .args(["--repo".as_ref(), repo.as_os_str()])
            .args(["--out".as_ref(), out.as_os_str()])
            .output()
            .unwrap();
        let mut all = String::from_utf8(output.stdout).unwrap();
        for name in ["gitleaks.json", "gitleaks-messages.json"] {
            all.push_str(&fs::read_to_string(out.join(name)).unwrap());
        }
        (output.status.code(), all)
    };
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("notes.md"), "nothing here\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "clean"]);
    let (code, report) = history_scan();
    assert_eq!(code, Some(0), "{report}");

    // Built from parts, so that this file holds no key.
    let secrets = [
        ["AKIA", "Q3EGRMWZK7HT2XNB"].concat(),
        ["ctx9", "sk-", &"q7Rk2_Zp9-Lm4Xv8Tn3".repeat(3)[..43]].concat(),
        ["sk-or", "-v1-", &"0123456789abcdef".repeat(4)].concat(),
        ["ctx9", "sk-", &"Hw3_nB8-qT5yKd1Rf6J".repeat(3)[..43]].concat(),
    ];
    let [in_file, also_in_file, in_message, in_tag] = &secrets;
    let head = || {
        let output = isolated::command("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&repo)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    fs::write(repo.join("env"), format!("{in_file}\n{also_in_file}\n")).unwrap();
    git(&repo, &["add", "."]);
    // The message of the commit with the file secrets holds one too: a finding in the file
    // must not carry it into the report.
    git(&repo, &["commit", "-q", "-m", &format!("add {in_message}")]);
    let added = head();
    git(&repo, &["rm", "-q", "env"]);
    git(&repo, &["commit", "-q", "-m", "remove"]);
    git(&repo, &["tag", "-a", "v1", "-m", &format!("release {in_tag}")]);

    let (code, report) = history_scan();
    assert_eq!(code, Some(1), "{report}");
    let in_message_of = format!("messages/{added}");
    for expected in [
        &added,
        &in_message_of,
        "messages/tags/v1",
        "aws-access-token",
        "context9-api-key",
        "openrouter-api-key",
        "Taggers (annotated tags):\n   1 t <t@example.invalid>",
    ] {
        assert!(report.contains(expected), "{expected}: {report}");
    }
    for secret in &secrets {
        assert!(!report.contains(secret), "the report is not redacted");
    }

    // A committed .gitleaksignore that names every finding changes nothing.
    let ignored: String = report
        .lines()
        .filter_map(|line| line.trim().strip_prefix("\"Fingerprint\": \""))
        .map(|rest| format!("{}\n", rest.split('"').next().unwrap()))
        .collect();
    assert!(ignored.contains(&added), "{report}");
    fs::write(repo.join(".gitleaksignore"), ignored).unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "ignore"]);
    let (code, report) = history_scan();
    assert_eq!(code, Some(1), "{report}");
    assert!(report.contains("aws-access-token"), "{report}");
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
