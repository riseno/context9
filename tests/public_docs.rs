//! What a visitor to the repository reads: the licence, the README, the client guides, the
//! policies and the templates.

use std::path::{Path, PathBuf};

use regex::Regex;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The targets of `file`'s Markdown links.
fn links(file: &str) -> Vec<String> {
    let link = Regex::new(r"\]\(([^)\s]+)\)").unwrap();
    link.captures_iter(&read(file))
        .map(|found| found[1].to_owned())
        .collect()
}

/// Panics unless the file `target` names, relative to `file`, exists.
fn assert_resolves(file: &str, target: &str) {
    let path = target.split('#').next().unwrap_or_default();
    if path.is_empty() {
        return;
    }
    let base = root().join(file);
    assert!(
        base.parent().unwrap().join(path).exists(),
        "{file}: {target} does not exist"
    );
}

#[test]
fn license_is_mit_and_named_license() {
    assert!(read("LICENSE").starts_with("MIT License\n"));
    assert!(!root().join("LICENSE.md").exists());
    for file in [
        "README.md",
        "CONTRIBUTING.md",
        "docs/RELEASING.md",
        ".github/workflows/release.yml",
    ] {
        assert!(!read(file).contains("LICENSE.md"), "{file} names LICENSE.md");
    }
}

#[test]
fn readme_has_the_sections_users_need() {
    let readme = read("README.md");
    let mut after = 0;
    for heading in [
        "Use it",
        "Connect an MCP client",
        "The Context7-compatible API",
        "Add a library",
        "Self-host in five minutes",
        "Configuration",
        "Licence",
        "Contributing",
        "Security",
    ] {
        let line = format!("\n## {heading}\n");
        let at = readme[after..]
            .find(&line)
            .unwrap_or_else(|| panic!("no `## {heading}` in order"));
        after += at + line.len() - 1;
    }
    assert!(readme.contains("free, rate-limited, no account needed to read"));
}

#[test]
fn every_readme_link_resolves() {
    for file in ["README.md", "CONTRIBUTING.md", "SECURITY.md", "CODE_OF_CONDUCT.md"] {
        for target in links(file) {
            if !target.starts_with("https://") {
                assert_resolves(file, &target);
            }
        }
    }
}

#[test]
fn security_md_has_a_private_path_and_no_email_placeholder() {
    let policy = read("SECURITY.md");
    assert!(policy.contains("/security/advisories/new"));
    assert!(policy.contains("Report a vulnerability"));
    assert!(!policy.contains("TODO") && !policy.contains("example.com") && !policy.contains('@'));
}

#[test]
fn code_of_conduct_credits_contributor_covenant() {
    let code = read("CODE_OF_CONDUCT.md");
    assert!(code.contains("[Contributor Covenant][homepage], version 2.1"));
    assert!(code.contains("report privately as in [SECURITY.md](SECURITY.md)"));
    assert!(!code.contains("[INSERT"));
}

#[test]
fn templates_exist_and_forbid_secrets() {
    for file in [
        "ISSUE_TEMPLATE/bug_report.yml",
        "ISSUE_TEMPLATE/feature_request.yml",
        "ISSUE_TEMPLATE/library_request.yml",
        "PULL_REQUEST_TEMPLATE.md",
    ] {
        assert!(
            read(&format!(".github/{file}")).contains("Do not paste secrets or API keys"),
            "{file}"
        );
    }
    let config: serde_yaml::Value = serde_yaml::from_str(&read(".github/ISSUE_TEMPLATE/config.yml")).unwrap();
    assert!(config["contact_links"].is_sequence());
    for form in ["bug_report", "feature_request", "library_request"] {
        let form: serde_yaml::Value =
            serde_yaml::from_str(&read(&format!(".github/ISSUE_TEMPLATE/{form}.yml"))).unwrap();
        assert!(form["body"].is_sequence());
    }
}

#[test]
fn clients_md_marks_what_was_tested() {
    let guide = read("docs/CLIENTS.md");
    let sections: Vec<&str> = guide.split("\n## ").skip(1).collect();
    assert_eq!(sections.len(), 6);
    for section in sections {
        assert!(
            section
                .lines()
                .any(|line| line.starts_with("Tested:") || line.starts_with("Not run here:")),
            "{}",
            section.lines().next().unwrap_or_default()
        );
    }
}

#[test]
fn llms_txt_links_exist() {
    let targets = links("public/llms.txt");
    assert!(!targets.is_empty());
    for target in targets {
        let path = target
            .strip_prefix("https://github.com/riseno/context9/blob/main/")
            .unwrap_or_else(|| panic!("{target} is not a file of this repository"));
        assert!(root().join(path).exists(), "{target}");
    }
}

#[test]
fn alerts_webhook_is_documented_as_optional() {
    for file in ["docs/QUICKSTART.md", "docs/ops/RUNBOOK.md"] {
        let text = read(file);
        let line = text
            .lines()
            .find(|line| line.contains("`ALERT_WEBHOOK_URL` is optional"))
            .unwrap_or_else(|| panic!("{file} does not say the webhook is optional"));
        for kept in ["no push notification", "/admin/status", "alerts.yml"] {
            assert!(line.contains(kept), "{file}: {kept}");
        }
    }
}

#[test]
fn dependabot_watches_all_three_ecosystems() {
    let config: serde_yaml::Value = serde_yaml::from_str(&read(".github/dependabot.yml")).unwrap();
    let updates = config["updates"].as_sequence().unwrap();
    for ecosystem in ["github-actions", "cargo", "npm"] {
        let update = updates
            .iter()
            .find(|update| update["package-ecosystem"] == ecosystem)
            .unwrap_or_else(|| panic!("dependabot does not watch {ecosystem}"));
        assert_eq!(update["schedule"]["interval"], "weekly", "{ecosystem}");
        assert_eq!(update["cooldown"]["default-days"], 5, "{ecosystem}");
    }
}
