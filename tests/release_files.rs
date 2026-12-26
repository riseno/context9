//! The release: `.github/workflows/release.yml` read as text, and `scripts/release-check.sh` and
//! `scripts/release-notes.sh` run in a git repository built for each test.

use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn workflow() -> String {
    std::fs::read_to_string(Path::new(ROOT).join(".github/workflows/release.yml")).unwrap()
}

#[test]
fn release_is_always_a_draft() {
    let text = workflow();
    assert_eq!(text.matches("gh release").count(), 1);
    assert!(text.contains(r#"gh release create "$TAG" --draft --verify-tag"#));
    for banned in ["--latest", "--prerelease=false", "--draft=false", "publish", "gh api"] {
        assert!(!text.contains(banned), "{banned}");
    }
    let create = text.find("gh release create").unwrap();
    let step = &text[text[..create].rfind("- name:").unwrap()..create];
    assert!(step.contains("if: github.event_name == 'push'"), "{step}");
}

#[test]
fn release_job_alone_can_write() {
    let text = workflow();
    assert_eq!(text.matches(": write").count(), 1);
    assert!(!text.contains("write-all"));
    assert!(text.contains("\npermissions:\n    contents: read\n"));
    let release = &text[text.find("\n    release:\n").unwrap()..];
    assert!(release.contains("contents: write"));
}

#[test]
fn dispatch_defaults_to_a_dry_run() {
    let text = workflow();
    let input = &text[text.find("dry_run:").unwrap()..text.find("\npermissions:").unwrap()];
    assert!(
        input.contains("type: boolean") && input.contains("default: true"),
        "{input}"
    );
}

#[test]
fn no_secret_but_the_github_token() {
    let text = workflow();
    assert_eq!(text.matches("secrets").count(), 1);
    assert!(text.contains("${{ secrets.GITHUB_TOKEN }}"));
}

#[test]
fn the_matrix_names_three_targets() {
    let text = workflow();
    for (target, runner, container) in [
        ("x86_64-unknown-linux-gnu", "ubuntu-24.04", "rust:1.100-bookworm"),
        ("aarch64-unknown-linux-gnu", "ubuntu-24.04-arm", "rust:1.100-bookworm"),
        ("aarch64-apple-darwin", "macos-latest", "''"),
    ] {
        let entry = format!(
            "- target: {target}\n                      runner: {runner}\n                      container: {container}\n"
        );
        assert!(text.contains(&entry), "{entry}");
    }
    assert_eq!(text.matches("- target:").count(), 3);
    assert!(text.contains("container: ${{ matrix.container }}"));
    // The label moves to a new release, and the binaries' glibc with it.
    assert!(!text.contains("ubuntu-latest"));
}

/// The Linux binaries are built where the release image is, so both need the same glibc.
#[test]
fn linux_builds_in_the_dockerfiles_image() {
    let dockerfile = std::fs::read_to_string(Path::new(ROOT).join("Dockerfile")).unwrap();
    assert!(dockerfile.contains("FROM rust:1.100-bookworm AS build"));
}

struct Repo(TempDir);

impl Repo {
    fn new() -> Self {
        let repo = Repo(TempDir::new().unwrap());
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    /// A repository `release-check.sh v0.1.0` accepts.
    fn releasable() -> Self {
        let repo = Repo::new();
        repo.write("Cargo.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\n");
        repo.write("crates/b/Cargo.toml", "[package]\nname = \"b\"\nversion = \"0.1.0\"\n");
        repo.write("docs/ops/GO-LIVE.md", "(2 on an empty database)\n");
        repo.write("database/migrations/one.rs", "");
        repo.write("database/migrations/two.rs", "");
        repo.commit("chore: start");
        repo
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.0.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .env_remove("RELEASE_ALLOW_BRANCH")
            .env_remove("RELEASE_TAG_PUSHED");
        command
    }

    fn git(&self, args: &[&str]) {
        assert!(
            self.command("git").args(args).status().unwrap().success(),
            "git {args:?}"
        );
    }

    fn commit(&self, subject: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", subject]);
    }

    fn script(&self, name: &str, args: &[&str]) -> Command {
        let mut command = self.command("bash");
        command.arg(Path::new(ROOT).join("scripts").join(name)).args(args);
        command
    }

    fn notes(&self, previous: &str, tag: &str) -> String {
        let output = self.script("release-notes.sh", &[previous, tag]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }
}

fn assert_stops(output: Output, naming: &str) {
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(text.starts_with("STOP:") && text.lines().count() == 1, "{text}");
    assert!(text.contains(naming), "{text}");
}

fn assert_ok(output: Output) {
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "ok v0.1.0\n");
}

#[test]
fn notes_group_by_type() {
    let repo = Repo::new();
    repo.commit("feat: before the previous tag");
    repo.git(&["tag", "v0.1.0"]);
    for subject in ["feat(api): a", "fix!: b", "docs: c", "chore: d", "no type"] {
        repo.commit(subject);
    }
    repo.git(&["tag", "v0.2.0"]);
    repo.commit("feat: after the tag");

    let notes = repo.notes("v0.1.0", "v0.2.0");

    let shape: Vec<&str> = notes
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| match line.rsplit_once(" (") {
            Some((subject, _sha)) if line.starts_with("- ") => subject,
            _ => line,
        })
        .collect();
    assert_eq!(
        shape,
        [
            "## v0.2.0",
            "### Features",
            "- feat(api): a",
            "### Fixes",
            "- fix!: b",
            "### Docs",
            "- docs: c",
            "### Other",
            "- no type",
            "- chore: d",
            "Full list: `git log v0.1.0..v0.2.0`",
        ]
    );
}

#[test]
fn notes_link_to_the_origin_without_its_credentials() {
    let repo = Repo::new();
    repo.commit("feat: a");
    repo.git(&["remote", "add", "origin", "https://user:secret@example.invalid/o/r.git"]);

    let notes = repo.notes("", "v0.1.0");

    assert!(notes.contains("- feat: a ("), "{notes}");
    assert!(
        notes.ends_with("Full list: https://example.invalid/o/r/commits/v0.1.0\n"),
        "{notes}"
    );
}

#[test]
fn notes_never_execute_a_subject() {
    let repo = Repo::new();
    let marker = repo.0.path().join("pwned");
    let marker = marker.display();
    let subject = format!("fix: `touch {marker}` $(touch {marker}) %s \\n");
    repo.commit(&subject);

    let notes = repo.notes("", "v0.1.0");

    assert!(notes.contains(&format!("- {subject} (")), "{notes}");
    assert!(!repo.0.path().join("pwned").exists());
}

#[test]
fn notes_mention_nobody() {
    let repo = Repo::new();
    for subject in [
        "chore: bump `@types/node`",
        "fix: thanks @octocat, @org/team and (@hubot)",
        "fix: a stray ` before @octocat",
        "fix: escaped \\@octocat",
        "docs: write to someone@example.invalid",
        "@octocat did it",
    ] {
        repo.commit(subject);
    }

    let notes = repo.notes("", "v0.1.0");

    for line in [
        "- chore: bump `@types/node` (",
        "- fix: thanks `@octocat`, `@org/team` and (`@hubot`) (",
        "- fix: a stray  before `@octocat` (",
        "- fix: escaped `@octocat` (",
        "- docs: write to someone@example.invalid (",
        "- `@octocat` did it (",
    ] {
        assert!(notes.contains(line), "{line}\n{notes}");
    }
}

#[test]
fn an_empty_range_prints_a_heading_and_says_so() {
    let repo = Repo::new();
    repo.commit("feat: a");
    repo.git(&["tag", "v0.1.0"]);

    let notes = repo.notes("v0.1.0", "v0.1.0");

    assert!(notes.starts_with("## v0.1.0\n\nNo changes.\n"), "{notes}");
}

#[test]
fn check_accepts_a_good_state() {
    let repo = Repo::releasable();
    assert_ok(repo.script("release-check.sh", &["v0.1.0"]).output().unwrap());
}

#[test]
fn check_rejects_a_tag_that_does_not_match_cargo() {
    let repo = Repo::releasable();
    assert_stops(
        repo.script("release-check.sh", &["v0.2.0"]).output().unwrap(),
        "Cargo.toml",
    );

    repo.write("crates/b/Cargo.toml", "[package]\nname = \"b\"\nversion = \"0.0.9\"\n");
    repo.commit("chore: drift");
    assert_stops(
        repo.script("release-check.sh", &["v0.1.0"]).output().unwrap(),
        "crates/b",
    );
}

#[test]
fn check_rejects_a_dirty_tree() {
    let repo = Repo::releasable();
    repo.write("stray", "");
    assert_stops(repo.script("release-check.sh", &["v0.1.0"]).output().unwrap(), "clean");
}

#[test]
fn check_rejects_a_head_off_main_unless_allowed() {
    let repo = Repo::releasable();
    repo.git(&["switch", "-q", "-c", "side"]);
    repo.commit("feat: side");
    assert_stops(repo.script("release-check.sh", &["v0.1.0"]).output().unwrap(), "main");

    let mut allowed = repo.script("release-check.sh", &["v0.1.0"]);
    assert_ok(allowed.env("RELEASE_ALLOW_BRANCH", "1").output().unwrap());
}

#[test]
fn check_rejects_an_existing_tag() {
    let repo = Repo::releasable();
    repo.git(&["tag", "v0.1.0"]);
    assert_stops(
        repo.script("release-check.sh", &["v0.1.0"]).output().unwrap(),
        "already",
    );
}

#[test]
fn check_of_a_pushed_tag_wants_it_at_head() {
    let repo = Repo::releasable();
    let pushed = || {
        let mut check = repo.script("release-check.sh", &["v0.1.0"]);
        check.env("RELEASE_TAG_PUSHED", "1").output().unwrap()
    };
    assert_stops(pushed(), "HEAD");
    repo.git(&["tag", "-a", "-m", "v0.1.0", "v0.1.0"]);
    assert_ok(pushed());
    repo.commit("feat: later");
    assert_stops(pushed(), "HEAD");
}

#[test]
fn check_rejects_a_stale_migration_count() {
    let repo = Repo::releasable();
    repo.write("database/migrations/three.rs", "");
    repo.commit("feat: a migration");
    assert_stops(
        repo.script("release-check.sh", &["v0.1.0"]).output().unwrap(),
        "GO-LIVE",
    );
}

/// `docs/RELEASING.md` is followed to the letter by a worker that does not improvise.
#[test]
fn releasing_md_steps_are_runnable() {
    use std::os::unix::fs::PermissionsExt;

    let text = std::fs::read_to_string(Path::new(ROOT).join("docs/RELEASING.md")).unwrap();
    let (steps, template) = text.split_once("\n## Sonnet hand-off\n").unwrap();
    let steps: Vec<&str> = steps.split("\n## Step ").skip(1).collect();
    assert_eq!(steps.len(), 12);
    for (number, step) in (1..).zip(&steps) {
        assert!(step.starts_with(&format!("{number}: ")), "step {number}");
        for label in ["\n**Run**", "\n**Expect**", "\n**If different**"] {
            assert_eq!(step.matches(label).count(), 1, "step {number}: {label}");
        }
        assert!(
            step.contains("\n**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below."),
            "step {number}"
        );
        let run = &step[step.find("\n**Run**").unwrap()..step.find("\n**Expect**").unwrap()];
        let fence: Vec<&str> = run.split("```").collect();
        assert_eq!(fence.len(), 3, "step {number}: one fence");
        let command = fence[1].strip_prefix("sh\n").unwrap().trim_end();
        assert_eq!(command.lines().count(), 1, "step {number}: one command");
        assert!(!command.to_lowercase().contains("publish"), "step {number}");
        for script in command.split_whitespace().filter(|word| word.starts_with("scripts/")) {
            let meta = std::fs::metadata(Path::new(ROOT).join(script)).unwrap();
            assert!(meta.permissions().mode() & 0o111 != 0, "{script}");
        }
        // A bare `cd` would leave the worker's shell outside the repository.
        if let Some(cd) = command.find("cd ") {
            assert!(command[..cd].ends_with('('), "step {number}: cd outside a subshell");
        }
        // Only the commit that was dry-run is tagged.
        if number == 8 {
            let guard = command.find("--json headSha").expect("step 8 checks the dry run");
            assert!(guard < command.find("git tag").unwrap(), "{command}");
        }
        // Small workers have tool timeouts shorter than a run.
        if number == 5 || number == 9 {
            assert!(step.contains("in the background"), "step {number}");
        }
        assert_eq!(step.contains("git push"), number == 8, "step {number}");
        assert_eq!(step.contains("OWNER GO REQUIRED"), number == 8, "step {number}");
    }
    assert_eq!(text.matches("git push").count(), 1);
    assert!(
        !text.contains("release delete"),
        "deleting a draft is not the worker's to read"
    );
    for field in [
        "Step number:",
        "Command:",
        "Full output:",
        "git status:",
        "git log -3:",
        "Not done:",
    ] {
        assert!(template.contains(&format!("\n{field}")), "{field}");
    }
}
