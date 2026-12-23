use laravel::config::Section;

/// Agents' ratings of the documentation they were served (`POST /api/v2/feedback` and the MCP
/// tool `submit-docs-feedback`). Off unless the operator turns it on.
#[derive(Clone, Section)]
pub struct Feedback {
    #[env("FEEDBACK_ENABLED", default = false)]
    pub enabled: bool,
    /// Ratings one client network may send a day.
    #[env("FEEDBACK_PER_NETWORK_PER_DAY", default = 50)]
    pub per_network_per_day: u32,
    /// Ratings of one library one client network may send a day.
    #[env("FEEDBACK_PER_LIBRARY_PER_NETWORK_PER_DAY", default = 3)]
    pub per_library_per_network_per_day: u32,
}

impl Feedback {
    pub fn current() -> Feedback {
        laravel::config().section::<Feedback>().clone()
    }
}
