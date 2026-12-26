use std::ffi::OsStr;
use std::process::Command;

/// `program` with none of the caller's `GIT_*` variables or git config: an exported identity
/// beats `-c user.name`, `GIT_DIR` points git at another repository, and a global
/// `commit.gpgsign` breaks commits.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"GIT_") {
            command.env_remove(name);
        }
    }
    command
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    command
}
