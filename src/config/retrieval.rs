use laravel::config::Section;

/// The weights snippets are ranked by. The defaults are M3's ranking; `eval:run --set` tries
/// others on a clone.
#[derive(Debug, Clone, Section)]
pub struct Retrieval {
    /// Reciprocal rank fusion's constant: a place `r` in a ranking adds `weight / (rrf_k + r)`.
    #[env("RETRIEVAL_RRF_K", default = 60.0)]
    pub rrf_k: f64,
    #[env("RETRIEVAL_VECTOR_WEIGHT", default = 1.0)]
    pub vector_weight: f64,
    #[env("RETRIEVAL_FTS_WEIGHT", default = 1.0)]
    pub fts_weight: f64,
    /// The snippets each ranking, vector and full-text, contributes.
    #[env("RETRIEVAL_CANDIDATES", default = 100)]
    pub candidates: i64,
    /// Multiplies the score of a snippet in the requested language; 1 or less is off, so the 0.02
    /// that was added to the score before milestone 5 does not sink those snippets.
    #[env("RETRIEVAL_LANGUAGE_BOOST", default = 1.15)]
    pub language_boost: f64,
    /// Added, times the share of a snippet's title words the query holds, to its score.
    #[env("RETRIEVAL_TITLE_BOOST", default = 0.0)]
    pub title_boost: f64,
    /// Multiplies the score of a release-history snippet ([`is_history`]) unless the query asks
    /// about versions.
    ///
    /// [`is_history`]: crate::retrieval::rank::is_history
    #[env("RETRIEVAL_HISTORY_WEIGHT", default = 0.3)]
    pub history_weight: f64,
    /// The code snippets, and as many prose ones, one section (a document's snippets of one title)
    /// gives an answer; 0: all.
    #[env("RETRIEVAL_PER_SECTION", default = 1)]
    pub per_section: usize,
}

impl Retrieval {
    /// The settings, any candidate count under 1 taken as 1 and an `rrf_k` under 0 as 0: either
    /// would break every query. A language boost of 0 or less, or not a number, is off, as 0 was
    /// while the boost was added rather than multiplied.
    pub fn current() -> Retrieval {
        let mut tuning = laravel::config().section::<Retrieval>().clone();
        tuning.candidates = tuning.candidates.max(1);
        tuning.rrf_k = tuning.rrf_k.max(0.0);
        tuning.language_boost = boost_or_off(tuning.language_boost);
        tuning
    }

    /// Sets the field `key` names, as `eval:run --set rrf_k=30` does.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let bad = || format!("{key}: `{value}` is not a valid value");
        let number = || {
            value
                .parse::<f64>()
                .ok()
                .filter(|number| number.is_finite())
                .ok_or_else(bad)
        };
        match key {
            "rrf_k" => self.rrf_k = Some(number()?).filter(|k| *k >= 0.0).ok_or_else(bad)?,
            "vector_weight" => self.vector_weight = number()?,
            "fts_weight" => self.fts_weight = number()?,
            "language_boost" => self.language_boost = boost_or_off(number()?),
            "history_weight" => self.history_weight = number()?,
            "title_boost" => self.title_boost = number()?,
            "per_section" => self.per_section = value.parse().map_err(|_| bad())?,
            "candidates" => {
                self.candidates = value.parse().ok().filter(|count| *count > 0).ok_or_else(bad)?;
            }
            _ => return Err(format!("unknown retrieval setting `{key}`")),
        }
        Ok(())
    }
}

/// `boost`, or 1 (off) when it is under 1, NaN or infinite.
fn boost_or_off(boost: f64) -> f64 {
    if boost.is_finite() && boost > 1.0 { boost } else { 1.0 }
}
