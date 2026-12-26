//! `funding/ledger.json` and `funding/sponsors.json`, built into the binary: the operator's edit is a
//! commit and a deploy.

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ledger {
    /// The month the figures are for, `YYYY-MM`.
    #[serde(deserialize_with = "month")]
    pub updated: String,
    pub monthly_cost: Vec<CostLine>,
    pub received_monthly_usd: f64,
    pub library_cap: u64,
    pub cap_options: Vec<CapOption>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostLine {
    pub item: String,
    pub usd: f64,
    pub basis: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapOption {
    pub library_cap: u64,
    pub monthly_usd: f64,
    pub note: String,
}

impl Ledger {
    pub fn load() -> serde_json::Result<Self> {
        serde_json::from_str(include_str!("../funding/ledger.json"))
    }

    /// The month's cost in dollars, added in whole cents.
    pub fn total(&self) -> f64 {
        dollars(self.monthly_cost.iter().map(|line| cents(line.usd)).sum())
    }
}

/// What sponsorship does and does not buy, as `/sponsors` states it.
pub const NEUTRALITY_RULE: &str = "Sponsorship buys acknowledgement only, never ranking, priority, limits or \
                                   features. If money runs short, the service lowers its caps; it never charges.";

/// The monthly amounts, in dollars, from which a sponsor's name, logo and link are shown.
const NAMED_FROM: u32 = 25;
const LOGO_FROM: u32 = 100;
const LINK_FROM: u32 = 500;

#[derive(Serialize)]
pub struct Tier {
    usd: u32,
    name: &'static str,
    gets: &'static str,
}

pub const TIERS: [Tier; 4] = [
    Tier {
        usd: 5,
        name: "Thank you",
        gets: "Our thanks.",
    },
    Tier {
        usd: NAMED_FROM,
        name: "Supporter",
        gets: "Your name on this page.",
    },
    Tier {
        usd: LOGO_FROM,
        name: "Backer",
        gets: "Your name and logo.",
    },
    Tier {
        usd: LINK_FROM,
        name: "Sponsor",
        gets: "Your name, logo and a link.",
    },
];

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sponsor {
    pub name: String,
    /// Dollars a month.
    pub tier: u32,
    /// An `https` address.
    pub url: Option<String>,
    /// `/sponsors/<file>`, a file in `public/sponsors/`, so the CSP needs no other origin.
    pub logo: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SponsorFile {
    sponsors: Vec<Sponsor>,
}

/// The sponsors of `funding/sponsors.json`.
pub fn sponsors() -> serde_json::Result<Vec<Sponsor>> {
    listed(include_str!("../funding/sponsors.json"))
}

/// Those in `file` whose tier lists them, each with only what that tier shows.
pub fn listed(file: &str) -> serde_json::Result<Vec<Sponsor>> {
    let SponsorFile { mut sponsors } = serde_json::from_str(file)?;
    sponsors.retain(|sponsor| sponsor.tier >= NAMED_FROM);
    for sponsor in &mut sponsors {
        let tier = sponsor.tier;
        sponsor.url = sponsor
            .url
            .take()
            .filter(|url| tier >= LINK_FROM && url.starts_with("https://"));
        sponsor.logo = sponsor.logo.take().filter(|logo| {
            tier >= LOGO_FROM
                && logo
                    .strip_prefix("/sponsors/")
                    .is_some_and(|file| !file.is_empty() && !file.starts_with('.') && !file.contains('/'))
        });
    }
    Ok(sponsors)
}

/// What `received` leaves of `total` to cover, never below zero.
pub fn gap(total: f64, received: f64) -> f64 {
    dollars((cents(total) - cents(received)).max(0))
}

/// The page formats this as a date, so a value it can't read must fail here instead.
fn month<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = String::deserialize(deserializer)?;
    let digits = |part: &str, len| part.len() == len && part.bytes().all(|byte| byte.is_ascii_digit());
    match value.split_once('-') {
        Some((year, month)) if digits(year, 4) && digits(month, 2) && ("01"..="12").contains(&month) => Ok(value),
        _ => Err(D::Error::custom(format!("`{value}` is not a `YYYY-MM` month"))),
    }
}

fn cents(usd: f64) -> i64 {
    (usd * 100.0).round() as i64
}

fn dollars(cents: i64) -> f64 {
    cents as f64 / 100.0
}
