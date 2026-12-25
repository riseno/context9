use std::fmt;

use laravel::config::Section;

/// The encrypted copy of the database that `backup:run` puts outside the platform; unset
/// `BACKUP_S3_ENDPOINT` turns it off.
#[derive(Clone, Section)]
pub struct Backup {
    /// An S3-compatible endpoint, such as Cloudflare R2's `https://<account>.r2.cloudflarestorage.com`.
    #[env("BACKUP_S3_ENDPOINT", default = "")]
    pub endpoint: String,
    #[env("BACKUP_S3_BUCKET", default = "")]
    pub bucket: String,
    /// `auto` for R2.
    #[env("BACKUP_S3_REGION", default = "auto")]
    pub region: String,
    #[env("BACKUP_S3_ACCESS_KEY_ID", default = "")]
    pub access_key_id: String,
    #[env("BACKUP_S3_SECRET_ACCESS_KEY", default = "")]
    pub secret_access_key: String,
    /// The armoured gpg public key the dump is encrypted to; its private half stays with the owner.
    #[env("BACKUP_GPG_PUBLIC_KEY", default = "")]
    pub gpg_public_key: String,
    /// How long a backup may run before it is killed and alerted.
    #[env("BACKUP_TIMEOUT_SECONDS", default = 1800)]
    pub timeout_seconds: u64,
}

impl Backup {
    pub fn enabled(&self) -> bool {
        !self.endpoint.is_empty()
    }

    /// The variables the script needs besides `DATABASE_URL`.
    pub fn script_env(&self) -> [(&'static str, &str); 6] {
        [
            ("BACKUP_S3_ENDPOINT", &self.endpoint),
            ("BACKUP_S3_BUCKET", &self.bucket),
            ("BACKUP_S3_REGION", &self.region),
            ("BACKUP_S3_ACCESS_KEY_ID", &self.access_key_id),
            ("BACKUP_S3_SECRET_ACCESS_KEY", &self.secret_access_key),
            ("BACKUP_GPG_PUBLIC_KEY", &self.gpg_public_key),
        ]
    }
}

/// Everything but the credentials.
impl fmt::Debug for Backup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Backup")
            .field("endpoint", &self.endpoint)
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("access_key_id", &"[redacted]")
            .field("secret_access_key", &"[redacted]")
            .field("gpg_public_key", &self.gpg_public_key.len())
            .field("timeout_seconds", &self.timeout_seconds)
            .finish()
    }
}
