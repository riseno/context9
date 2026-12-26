use laravel::config::Section;

/// `library:seed`; its flags of the same names win.
#[derive(Clone, Debug, Section)]
pub struct Seed {
    /// Places of `LIBRARY_CAP` the seeder leaves for lookups and the operator.
    #[env("SEED_RESERVE", default = 40)]
    pub reserve: u64,
    /// The seeded libraries whose default version may be queued or indexing at once; at least 1.
    #[env("SEED_MAX_INFLIGHT", default = 2)]
    pub max_inflight: u64,
    /// The seed list, relative to the working directory.
    #[env("SEED_FILE", default = "seed/libraries.json")]
    pub file: String,
}

impl Seed {
    pub fn current() -> Seed {
        laravel::config().section::<Seed>().clone()
    }
}
