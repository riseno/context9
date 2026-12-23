//! robots.txt as RFC 9309 reads it.

const MAX_BYTES: usize = 1_000_000;
const MAX_RULES: usize = 10_000;
/// `*`s across the rules kept: each makes matching scan the rest of the path, so they cost far
/// more than plain rules.
const MAX_WILDCARDS: usize = 200;

/// The rules of one robots.txt for one crawler.
#[derive(Debug, Clone, Default)]
pub struct Robots {
    rules: Vec<Rule>,
    crawl_delay: Option<f64>,
    sitemaps: Vec<String>,
}

#[derive(Debug, Clone)]
struct Rule {
    allow: bool,
    pattern: String,
}

/// The rules of the groups naming the agent, or of the `*` groups.
#[derive(Default)]
struct Groups {
    rules: Vec<Rule>,
    wildcards: usize,
    crawl_delay: Option<f64>,
}

impl Robots {
    /// Reads the first megabyte of `text` for the crawler whose product token is `agent`:
    /// the groups naming it, else the `*` groups, at most 10,000 rules holding at most 200 `*`s.
    pub fn parse(text: &str, agent: &str) -> Robots {
        let text = &text[..text.floor_char_boundary(MAX_BYTES)];
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let (mut named, mut star) = (Groups::default(), Groups::default());
        // A group naming the agent wins even with no rules, which allows everything.
        let mut named_found = false;
        let mut sitemaps = Vec::new();
        // The agents of the group being read, and whether its agent lines are over.
        let (mut agents, mut in_rules) = (Vec::<String>::new(), false);
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default().trim();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "user-agent" => {
                    if in_rules {
                        agents.clear();
                        in_rules = false;
                    }
                    named_found |= value.eq_ignore_ascii_case(agent);
                    agents.push(value.to_ascii_lowercase());
                }
                "sitemap" if !value.is_empty() && sitemaps.len() < MAX_RULES => sitemaps.push(value.to_owned()),
                key @ ("allow" | "disallow" | "crawl-delay") => {
                    in_rules = true;
                    let mut targets = Vec::with_capacity(2);
                    if agents.iter().any(|name| name.eq_ignore_ascii_case(agent)) {
                        targets.push(&mut named);
                    }
                    if agents.iter().any(|name| name == "*") {
                        targets.push(&mut star);
                    }
                    for groups in targets {
                        match key {
                            "crawl-delay" => {
                                let delay = value
                                    .parse::<f64>()
                                    .ok()
                                    .filter(|delay| delay.is_finite() && *delay >= 0.0);
                                groups.crawl_delay = groups.crawl_delay.or(delay);
                            }
                            // An empty `Disallow:` allows everything, which no rule also does.
                            _ if value.is_empty() => {}
                            _ => {
                                let wildcards = groups.wildcards + value.matches('*').count();
                                if groups.rules.len() < MAX_RULES && wildcards <= MAX_WILDCARDS {
                                    groups.wildcards = wildcards;
                                    groups.rules.push(Rule {
                                        allow: key == "allow",
                                        pattern: value.to_owned(),
                                    });
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let groups = if named_found { named } else { star };
        Robots {
            rules: groups.rules,
            crawl_delay: groups.crawl_delay,
            sitemaps,
        }
    }

    pub fn allow_all() -> Robots {
        Robots::default()
    }

    pub fn disallow_all() -> Robots {
        Robots {
            rules: vec![Rule {
                allow: false,
                pattern: "/".to_owned(),
            }],
            ..Robots::default()
        }
    }

    /// The longest matching pattern decides, `Allow` winning a tie; no match allows.
    /// `/robots.txt` itself is always allowed.
    pub fn allowed(&self, path_and_query: &str) -> bool {
        if path_and_query == "/robots.txt" {
            return true;
        }
        self.rules
            .iter()
            .filter(|rule| matches(&rule.pattern, path_and_query))
            .max_by_key(|rule| (rule.pattern.len(), rule.allow))
            .is_none_or(|rule| rule.allow)
    }

    /// Seconds to wait between requests, if the group asks.
    pub fn crawl_delay(&self) -> Option<f64> {
        self.crawl_delay
    }

    pub fn sitemaps(&self) -> &[String] {
        &self.sitemaps
    }
}

/// A robots pattern against a path: `*` matches any run of characters, a final `$` anchors the end.
fn matches(pattern: &str, path: &str) -> bool {
    let (pattern, anchored) = match pattern.strip_suffix('$') {
        Some(pattern) => (pattern, true),
        None => (pattern, false),
    };
    let mut parts = pattern.split('*');
    let Some(mut rest) = path.strip_prefix(parts.next().unwrap_or_default()) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return !anchored || rest.is_empty();
    };
    // Each part as early as it occurs leaves the most text for the rest.
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    if anchored {
        rest.ends_with(last)
    } else {
        rest.contains(last)
    }
}
