//! The deploy files: the Laravel Cloud variables (`deploy/cloud.env.example`), the self-host
//! stack (`deploy/compose.prod.yaml`, its env example and `deploy/gen-secrets.sh`) and the dev
//! `compose.yaml`. The compose checks run on the YAML as written and, where docker is installed,
//! on what `docker compose config` resolves it to. Also the CI workflow's toolchains and the Node
//! pin that CI and Cloud build with.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::ops::RangeInclusive;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::OnceLock;

use app::config::embeddings::Embeddings;
use app::config::production;
use laravel::config::Env;
use laravel::testing::prelude::Application;
use regex::Regex;
use serde_json::Value;

const SELF_HOST: &str = "deploy/compose.prod.yaml";
const SELF_HOST_ENV: &str = "deploy/.env.production.example";
const CLOUD_ENV: &str = "deploy/cloud.env.example";
const DEV: &str = "compose.yaml";
const CI: &str = ".github/workflows/ci.yml";

/// The services that keep running between requests, on the self-host box: read-only roots.
const APP_SERVICES: [&str; 4] = ["server", "worker", "worker-ondemand", "scheduler"];

fn read(path: &str) -> String {
    let full = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(full).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The YAML file as JSON, its anchors and merge keys applied.
fn yaml(path: &str) -> Value {
    let mut value: serde_yaml::Value =
        serde_yaml::from_str(&read(path)).unwrap_or_else(|error| panic!("{path}: {error}"));
    value.apply_merge().unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::to_value(value).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The self-host compose file as written, and as `docker compose config` resolves it with the
/// env example when docker is installed.
fn self_host() -> &'static [(&'static str, Value)] {
    static FORMS: OnceLock<Vec<(&str, Value)>> = OnceLock::new();
    FORMS.get_or_init(|| {
        let mut forms = vec![("as written", yaml(SELF_HOST))];
        let resolved = Command::new("docker")
            .args([
                "compose",
                "-p",
                "context9-m5-check",
                "-f",
                SELF_HOST,
                "--env-file",
                SELF_HOST_ENV,
            ])
            .args(["config", "--format", "json"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output();
        match resolved {
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(output.status.success(), "docker compose config failed: {stderr}");
                forms.push(("resolved", serde_json::from_slice(&output.stdout).expect("JSON")));
            }
            Err(error) => eprintln!("docker is not installed ({error}): checking {SELF_HOST} as written only"),
        }
        forms
    })
}

fn services(compose: &Value) -> &serde_json::Map<String, Value> {
    compose["services"].as_object().expect("a services map")
}

/// A YAML scalar as text: compose takes `"5"` and `5` alike.
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The networks a service joins, from a list or a map.
fn networks(service: &Value) -> Vec<String> {
    match &service["networks"] {
        Value::Array(names) => names.iter().map(text).collect(),
        Value::Object(map) => map.keys().cloned().collect(),
        _ => Vec::new(),
    }
}

/// The ports a service publishes, as `(host address, port)`; an empty address is every interface.
fn published(service: &Value) -> Vec<(String, String)> {
    let ports = service["ports"].as_array().map_or(&[][..], Vec::as_slice);
    ports
        .iter()
        .map(|port| {
            (
                port["host_ip"].as_str().unwrap_or_default().to_owned(),
                text(&port["published"]),
            )
        })
        .collect()
}

/// Where a service's volumes and binds are mounted.
fn mount_targets(service: &Value) -> Vec<String> {
    let volumes = service["volumes"].as_array().map_or(&[][..], Vec::as_slice);
    volumes
        .iter()
        .map(|volume| match volume {
            Value::String(short) => short.split(':').nth(1).unwrap_or_default().to_owned(),
            long => text(&long["target"]),
        })
        .collect()
}

/// `768m`, `1g` or `805306368` in bytes.
fn bytes(limit: &Value) -> u64 {
    let limit = text(limit).to_ascii_lowercase();
    let (number, unit) = limit.split_at(limit.trim_end_matches(char::is_alphabetic).len());
    let number: u64 = number
        .parse()
        .unwrap_or_else(|_| panic!("`{limit}` is not a memory limit"));
    number
        * match unit {
            "" | "b" => 1,
            "k" => 1 << 10,
            "m" => 1 << 20,
            "g" => 1 << 30,
            _ => panic!("`{limit}` is not a memory limit"),
        }
}

fn hundredths_of_a_cpu(cpus: &Value) -> u64 {
    let cpus: f64 = text(cpus)
        .parse()
        .unwrap_or_else(|_| panic!("`{cpus}` is not a CPU limit"));
    (cpus * 100.0).round() as u64
}

/// The `NAME=value` lines of an env file, comments left out.
fn assignments(env: &str) -> BTreeMap<String, String> {
    env.lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

/// An application on `variables` alone, as production reads them.
fn app_on(variables: impl IntoIterator<Item = (String, String)>) -> Application {
    app::configure().replace_env(Env::from_iter(variables)).create()
}

/// `deploy/cloud.env.example`: the custom variables, the secrets it names (`# NAME=`), and the
/// variables it says Cloud sets (`# Cloud sets: …`).
struct CloudEnv {
    variables: BTreeMap<String, String>,
    secrets: BTreeSet<String>,
    injected: Vec<String>,
}

fn cloud_env() -> CloudEnv {
    let example = read(CLOUD_ENV);
    let secret = Regex::new(r"^# ([A-Z][A-Z0-9_]*)=$").unwrap();
    CloudEnv {
        variables: assignments(&example),
        secrets: example
            .lines()
            .filter_map(|line| Some(secret.captures(line)?[1].to_owned()))
            .collect(),
        injected: example
            .lines()
            .find_map(|line| line.strip_prefix("# Cloud sets: "))
            .expect("a `# Cloud sets: ` line")
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
    }
}

impl CloudEnv {
    /// The environment on Cloud: these variables, every secret set, and what Cloud injects.
    fn app(&self) -> Application {
        let injected = [
            ("APP_KEY", "base64:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="),
            ("APP_ENV", "production"),
            ("APP_DEBUG", "false"),
            ("APP_URL", "https://context9.example.com"),
            (
                "DATABASE_URL",
                "postgres://context9:generated-secret@127.0.0.1:1/context9",
            ),
            ("LARAVEL_CLOUD", "1"),
        ];
        let secrets = self.secrets.iter().map(|name| (name.clone(), "s".repeat(40)));
        let injected = injected.map(|(name, value)| (name.to_owned(), value.to_owned()));
        app_on(self.variables.clone().into_iter().chain(secrets).chain(injected))
    }
}

/// `rust-toolchain.toml` (minimal profile) wins over the toolchain action, so the job installs
/// the components for that toolchain itself.
#[test]
fn ci_installs_the_components_it_runs() {
    let ci = yaml(CI);
    let steps = ci["jobs"]["rust"]["steps"].as_array().expect("the rust job's steps");
    let step = |command: &str| {
        steps
            .iter()
            .position(|step| step["run"].as_str().is_some_and(|run| run.contains(command)))
            .unwrap_or_else(|| panic!("no step runs `{command}`"))
    };

    assert!(step("rustup component add rustfmt clippy") < step("cargo fmt"));
}

#[test]
fn ci_runs_the_audit() {
    let ci = yaml(CI);
    let job = &ci["jobs"]["audit"];
    assert_ne!(job["continue-on-error"], true, "the audit job may not be ignored");
    let steps = job["steps"].as_array().expect("the audit job's steps");
    assert!(steps.iter().all(|step| step["continue-on-error"] != true));
    assert!(job.get("if").is_none() && steps.iter().all(|step| step.get("if").is_none()));
    let uses = |action: &str| {
        steps
            .iter()
            .find(|step| step["uses"].as_str().is_some_and(|uses| uses.starts_with(action)))
            .unwrap_or_else(|| panic!("no audit step uses {action}"))
    };
    // Its defaults run `check` on every feature; an input could narrow that.
    assert!(uses("EmbarkStudios/cargo-deny-action@v2").get("with").is_none());
    uses("rustsec/actions/cargo-audit-install@");
    assert!(steps.iter().any(|step| step["run"] == "cargo audit"));
}

/// Cloud picks its own Node for a Rust application (`docs/m7/NODE.md`), so `engines` allows it;
/// `.node-version` stays for development.
#[test]
fn node_pin_matches_what_cloud_honours() {
    for path in [".node-version", ".nvmrc"] {
        assert_eq!(read(path), "22\n", "{path}");
    }
    let package: Value = serde_json::from_str(&read("package.json")).expect("JSON");
    assert_eq!(package["engines"]["node"], "^22.18.0 || ^24.11.0 || >=26");
    for doc in ["docs/ops/LARAVEL-CLOUD.md", "docs/ops/BUILD.md"] {
        assert!(read(doc).contains("Cloud's build ignores `.node-version`"), "{doc}");
    }

    let ci = yaml(CI);
    let versions: Vec<String> = ci["jobs"]
        .as_object()
        .expect("jobs")
        .values()
        .filter_map(|job| job["steps"].as_array())
        .flatten()
        .filter_map(|step| step["with"].get("node-version"))
        .map(text)
        .collect();
    assert!(!versions.is_empty(), "{CI} sets up Node");
    for version in versions {
        assert!(["22", "24"].contains(&version.as_str()), "{CI}: node-version {version}");
    }
}

#[test]
fn only_caddy_publishes_ports() {
    for (form, compose) in self_host() {
        let publishing: Vec<&String> = services(compose)
            .iter()
            .filter(|(_, service)| !published(service).is_empty())
            .map(|(name, _)| name)
            .collect();
        assert_eq!(publishing, ["caddy"], "{form}");

        for (address, port) in published(&compose["services"]["caddy"]) {
            assert!(
                address.is_empty() && ["80", "443"].contains(&port.as_str()),
                "{form}: {address}:{port}"
            );
        }
    }
}

#[test]
fn every_service_has_limits_and_a_restart_policy() {
    for (form, compose) in self_host() {
        let services = services(compose);
        let one_shots: BTreeSet<&String> = services
            .values()
            .filter_map(|service| service["depends_on"].as_object())
            .flatten()
            .filter(|(_, dependency)| dependency["condition"] == "service_completed_successfully")
            .map(|(name, _)| name)
            .collect();
        let (mut memory, mut cpus) = (0, 0);

        for (name, service) in services {
            let restart = if one_shots.contains(name) {
                "no"
            } else {
                "unless-stopped"
            };
            assert_eq!(service["restart"], restart, "{form}: {name}");
            assert_eq!(service["logging"]["driver"], "json-file", "{form}: {name}");
            assert_eq!(
                text(&service["logging"]["options"]["max-size"]),
                "20m",
                "{form}: {name}"
            );
            assert_eq!(text(&service["logging"]["options"]["max-file"]), "5", "{form}: {name}");
            assert!(
                !service["mem_limit"].is_null() && !service["cpus"].is_null(),
                "{form}: {name}"
            );
            memory += bytes(&service["mem_limit"]);
            cpus += hundredths_of_a_cpu(&service["cpus"]);
        }
        assert!(memory <= 8 << 30, "{form}: {memory} bytes of memory limits");
        assert!(cpus <= 400, "{form}: {cpus} hundredths of a CPU");

        for name in APP_SERVICES {
            let service = &services[name];
            assert_eq!(service["read_only"], true, "{form}: {name}");
            assert!(
                service["tmpfs"]
                    .as_array()
                    .is_some_and(|tmpfs| tmpfs.contains(&"/tmp".into())),
                "{form}: {name}"
            );
            assert!(
                mount_targets(service).contains(&"/var/lib/context9/ingest".to_owned()),
                "{form}: {name}"
            );
        }
    }
}

#[test]
fn postgres_and_ollama_are_not_reachable_from_outside() {
    for (form, compose) in self_host() {
        let c9 = &compose["networks"]["c9"];
        assert_eq!(c9["internal"], true, "{form}");
        assert_eq!(c9["ipam"]["config"][0]["subnet"], "172.28.0.0/24", "{form}");
        for name in ["postgres", "embeddings", "query-embeddings"] {
            let service = &compose["services"][name];
            assert_eq!(published(service), [], "{form}: {name}");
            assert_eq!(networks(service), ["c9"], "{form}: {name}");
        }
    }

    for (name, service) in services(&yaml(DEV)) {
        for port in service["ports"].as_array().map_or(&[][..], Vec::as_slice) {
            let port = text(port);
            assert!(
                port.starts_with("127.0.0.1:"),
                "{DEV}: {name} publishes {port} beyond loopback"
            );
        }
    }
}

/// Caddy is on `egress` too, where `server` would resolve to an address it is not trusted
/// from: it reaches the server by a name the server has on `c9` only.
#[test]
fn caddy_reaches_the_server_on_c9_only() {
    let upstreams: BTreeSet<String> = Regex::new(r"reverse_proxy\s+(?:/\S+\s+)?([^\s:{]+):8000")
        .unwrap()
        .captures_iter(&read("deploy/Caddyfile"))
        .map(|upstream| upstream[1].to_owned())
        .collect();
    assert!(!upstreams.is_empty(), "the Caddyfile proxies to the server");

    for (form, compose) in self_host() {
        let server = &compose["services"]["server"];
        let aliases = server["networks"]["c9"]["aliases"].as_array().expect("aliases on c9");
        for upstream in &upstreams {
            assert!(
                aliases.contains(&upstream.as_str().into()),
                "{form}: {upstream} is not a c9 alias"
            );
            assert!(
                !services(compose).contains_key(upstream),
                "{form}: {upstream} names a service"
            );
        }
    }
}

/// `172.28.0.0/24` as its first and last addresses.
fn address_range(cidr: &Value) -> RangeInclusive<Ipv4Addr> {
    let cidr = text(cidr);
    let (base, prefix) = cidr.split_once('/').unwrap_or_else(|| panic!("`{cidr}` is not a CIDR"));
    let base = u32::from(base.parse::<Ipv4Addr>().expect("an IPv4 address"));
    let hosts = u32::MAX >> prefix.parse::<u32>().expect("a prefix length");
    Ipv4Addr::from(base & !hosts)..=Ipv4Addr::from(base | hosts)
}

#[test]
fn self_host_trusts_only_the_edge() {
    for (form, compose) in self_host() {
        let pinned: Vec<(&str, &str, &str)> = services(compose)
            .iter()
            .flat_map(|(name, service)| {
                let joined = service["networks"].as_object().into_iter().flatten();
                joined.filter_map(move |(on, network)| {
                    Some((name.as_str(), on.as_str(), network["ipv4_address"].as_str()?))
                })
            })
            .collect();
        let [("caddy", "c9", edge)] = pinned[..] else {
            panic!("{form}: only Caddy pins an address, on c9: {pinned:?}");
        };

        let address: Ipv4Addr = edge.parse().expect("an IPv4 address");
        let ipam = &compose["networks"]["c9"]["ipam"]["config"][0];
        assert!(
            address_range(&ipam["subnet"]).contains(&address),
            "{form}: {edge} is off c9"
        );
        // Compose starts Caddy last: a dynamic address before it must never be Caddy's.
        assert!(
            !address_range(&ipam["ip_range"]).contains(&address),
            "{form}: {edge} can be handed to another container"
        );

        for name in APP_SERVICES {
            let proxies = &compose["services"][name]["environment"]["TRUSTED_PROXIES"];
            assert_eq!(text(proxies), format!("{edge}/32"), "{form}: {name}");
        }
    }
}

#[test]
fn no_secret_is_in_the_compose_file_or_the_examples() {
    let assignment = Regex::new(r"^\s*#?\s*([A-Z][A-Z0-9_]*)\s*[=:]\s*(.*)$").unwrap();
    let secret_name = Regex::new(r"PASSWORD|SECRET|TOKEN($|_)|_KEY$|DSN|WEBHOOK_URL").unwrap();
    let credentials = Regex::new(r"://[^/@\s:]+:([^@\s]*)@").unwrap();
    let long_run = Regex::new(r"[A-Za-z0-9]{20,}").unwrap();

    for path in [SELF_HOST, SELF_HOST_ENV, CLOUD_ENV] {
        for (index, line) in read(path).lines().enumerate() {
            let at = format!("{path}:{}", index + 1);
            if let Some(found) = assignment.captures(line)
                && secret_name.is_match(&found[1])
            {
                let value = found[2].trim().trim_matches(['"', '\'']);
                assert!(
                    value.is_empty() || value.starts_with("${"),
                    "{at}: `{}` has a value",
                    &found[1]
                );
            }
            for found in credentials.captures_iter(line) {
                assert!(found[1].starts_with("${"), "{at}: a URL holds a password");
            }
            for run in long_run.find_iter(line).map(|run| run.as_str()) {
                let random =
                    run.contains(|c: char| c.is_ascii_digit()) && run.contains(|c: char| c.is_ascii_alphabetic());
                assert!(!random, "{at}: a random-looking value");
            }
            assert!(!line.to_ascii_lowercase().contains("password=password"), "{at}");
        }
    }
}

#[test]
fn the_cloud_env_example_matches_config_check() {
    let cloud = cloud_env();

    let injected = [
        "APP_KEY",
        "APP_ENV",
        "APP_DEBUG",
        "APP_URL",
        "DATABASE_URL",
        "LARAVEL_CLOUD",
        "LOG_CHANNEL",
        "CACHE_STORE",
    ];
    assert_eq!(cloud.injected, injected);
    let secrets = [
        "ALERT_WEBHOOK_URL",
        "BACKUP_GPG_PUBLIC_KEY",
        "BACKUP_S3_ACCESS_KEY_ID",
        "BACKUP_S3_SECRET_ACCESS_KEY",
        "EMBEDDINGS_API_KEY",
        "GITHUB_CLIENT_ID",
        "GITHUB_CLIENT_SECRET",
        "GITHUB_TOKEN",
        "INGEST_ADMIN_TOKEN",
        "INGEST_WEBHOOK_SECRET",
    ];
    assert_eq!(cloud.secrets, secrets.map(str::to_owned).into());
    for name in cloud.variables.keys().chain(&cloud.secrets) {
        assert!(!cloud.injected.contains(name), "`{name}` is Cloud's to set");
    }
    // The hosted profile trusts Cloud's proxy and answers `/metrics` with 404.
    for name in ["TRUSTED_PROXIES", "METRICS_TOKEN"] {
        assert!(
            !cloud.variables.contains_key(name) && !cloud.secrets.contains(name),
            "`{name}` is set"
        );
    }
    for (name, value) in [
        ("SESSION_DRIVER", "database"),
        ("SESSION_ENCRYPT", "true"),
        ("QUEUE_CONNECTION", "database"),
        ("OPERATOR_GITHUB_IDS", ""),
        // Off until the client-IP check passes (GO-LIVE).
        ("ONDEMAND_ENABLED", "false"),
        ("QUERY_EMBED_TOKENS_PER_DAY", "2000000"),
        ("DOCS_SITE_THIN_FILES", "8"),
        ("DOCS_SITE_THIN_BYTES", "60000"),
        ("DOCS_SITE_MAX_PAGES", "120"),
    ] {
        assert_eq!(cloud.variables.get(name).map(String::as_str), Some(value), "{name}");
    }

    assert_eq!(production::problems(cloud.app().config()), Vec::<String>::new());
    assert_eq!(production::unfinished(cloud.app().config()), Vec::<String>::new());
}

#[test]
fn the_hosted_profile_is_openrouter_qwen_1024() {
    let cloud = cloud_env();
    let app = cloud.app();
    let embeddings = app.config().section::<Embeddings>();

    assert_eq!(embeddings.url, "https://openrouter.ai/api/v1");
    assert_eq!(embeddings.query_url, "");
    assert_eq!(embeddings.model, "qwen/qwen3-embedding-8b");
    assert_eq!((embeddings.dimensions, embeddings.request_dimensions), (1024, 1024));
    assert_eq!(
        (embeddings.document_prefix.as_str(), embeddings.query_prefix.as_str()),
        ("search_document: ", "search_query: ")
    );
    assert_eq!(embeddings.query_timeout_seconds, 5);
    assert!(cloud.secrets.contains("EMBEDDINGS_API_KEY"));
}

#[test]
fn the_self_host_profile_is_ollama_nomic() {
    let compose = yaml(SELF_HOST);
    let services = services(&compose);
    for name in ["embeddings", "query-embeddings", "models"] {
        assert_eq!(services[name]["image"], "ollama/ollama", "{name}");
    }
    assert_eq!(
        text(&services["query-embeddings"]["environment"]["OLLAMA_KEEP_ALIVE"]),
        "-1"
    );
    let pull = services["models"]["entrypoint"]
        .as_array()
        .expect("an entrypoint")
        .iter()
        .map(text);
    assert!(pull.collect::<String>().contains("ollama pull nomic-embed-text"));

    let environment = services["server"]["environment"].as_object().expect("an environment");
    let compose_env = environment.iter().map(|(name, value)| (name.clone(), text(value)));
    let app = app_on(assignments(&read(SELF_HOST_ENV)).into_iter().chain(compose_env));
    let embeddings = app.config().section::<Embeddings>();

    assert_eq!(embeddings.url, "http://embeddings:11434/v1");
    assert_eq!(embeddings.query_url, "http://query-embeddings:11434/v1");
    assert_eq!(embeddings.model, "nomic-embed-text");
    assert_eq!((embeddings.dimensions, embeddings.request_dimensions), (768, 0));
    assert_eq!(embeddings.document_prefix, "search_document: ");
    assert_eq!(embeddings.query_prefix, "search_query: ");
}

/// The latency probe is pointed at production by the deployer: it only reads.
#[test]
fn latency_probe_reads_only() {
    let script = read("scripts/latency-probe.sh");
    for forbidden in ["POST", "PUT", "DELETE", "-X"] {
        assert!(
            !script.contains(forbidden),
            "scripts/latency-probe.sh has `{forbidden}`"
        );
    }
    // curl sends `--data*` as a body unless `-G` puts it in the URL.
    assert!(script.contains(" -G "), "the probe's curl has no -G");
    let rest = script.replace("--data-urlencode", "").replace("mktemp -d", "");
    let body = Regex::new(r#"--data|--request|\s-[A-Za-z]*d[\s'"@=]"#).unwrap();
    assert_eq!(body.find(&rest).map(|found| found.as_str()), None);
}

fn gen_secrets(out: &Path) -> Output {
    Command::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("deploy/gen-secrets.sh"))
        .arg(out)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("C9_SERVER", env!("CARGO_BIN_EXE_context9-server"))
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .expect("deploy/gen-secrets.sh runs")
}

#[test]
fn gen_secrets_writes_a_private_file_once() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gen-secrets");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join(".env.production");

    let first = gen_secrets(&out);
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(std::fs::metadata(&out).unwrap().permissions().mode() & 0o777, 0o600);
    let written = std::fs::read_to_string(&out).unwrap();
    let values = assignments(&written);
    assert_eq!(
        values.keys().collect::<Vec<_>>(),
        assignments(&read(SELF_HOST_ENV)).keys().collect::<Vec<_>>()
    );
    assert!(values["APP_KEY"].starts_with("base64:"), "APP_KEY is not a key");
    let generated = [
        "POSTGRES_PASSWORD",
        "INGEST_ADMIN_TOKEN",
        "INGEST_WEBHOOK_SECRET",
        "METRICS_TOKEN",
    ];
    let hex = Regex::new("^[0-9a-f]{64}$").unwrap();
    for name in generated {
        assert!(hex.is_match(&values[name]), "{name} is not 64 random hex digits");
    }
    assert_eq!(
        generated
            .map(|name| &values[name])
            .iter()
            .collect::<BTreeSet<_>>()
            .len(),
        4
    );
    for name in [
        "C9_HOST",
        "GITHUB_TOKEN",
        "GITHUB_CLIENT_ID",
        "GITHUB_CLIENT_SECRET",
        "OPERATOR_GITHUB_IDS",
    ] {
        assert_eq!(values[name], "", "{name} is the owner's to fill in");
    }

    let again = gen_secrets(&out);
    assert!(!again.status.success(), "a second run overwrote the file");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), written);
}

#[test]
fn hostile_check_1_allows_for_the_time_it_took() {
    let bash = |script: &str| {
        Command::new("bash")
            .args([
                "-c",
                &format!("HOSTILE_SOURCE_ONLY=1; source deploy/hostile.sh; {script}"),
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("bash")
    };
    let printed = |script: &str| String::from_utf8_lossy(&bash(script).stdout).trim().to_owned();

    assert_eq!(printed("allowance 7 60"), "7");
    assert_eq!(printed("allowance 0 60"), "0");
    assert_eq!(printed("allowance 7"), "7");
    assert_eq!(printed("allowance 1 90"), "2", "rounds up");

    // The first production boot: 20 answered in under 8 s, the counter down to 46.
    assert!(bash("counted_down 20 46 8").status.success());
    assert!(
        !bash("counted_down 20 59 8").status.success(),
        "a counter that never moved"
    );
    assert!(
        !bash("counted_down 20 59 30").status.success(),
        "never moved, on a slow run"
    );
    assert!(!bash("counted_down 0 60 8").status.success(), "nothing answered");
}
