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
    /// Another seed list, relative to the working directory; empty for the committed one, which
    /// is built in.
    #[env("SEED_FILE", default = "")]
    pub file: String,
    /// `library:seed` stops adding after this many minutes and returns within 3 more; 0 for no
    /// limit. Laravel Cloud's Commands tab stops a command after 30.
    #[env("SEED_MAX_MINUTES", default = 25)]
    pub max_minutes: u64,
    /// `library:seed` adds nothing while the database holds this many bytes or more; 0 for no
    /// limit.
    #[env("SEED_MAX_DB_BYTES", default = 0)]
    pub max_db_bytes: u64,
}

impl Seed {
    pub fn current() -> Seed {
        laravel::config().section::<Seed>().clone()
    }
}
