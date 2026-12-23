use std::path::{Path, PathBuf};
use std::process::Command;

/// A bare repository built from `files`, cloned as `file://{path}`. It serves filtered clones,
/// as GitHub does.
pub struct Repo {
    pub path: PathBuf,
}

impl Repo {
    pub fn new(files: &[(&str, &str)]) -> Repo {
        Repo::with_symlinks(files, &[])
    }

    /// A repository of `files` and of symlinks given as `(path, target)`.
    pub fn with_symlinks(files: &[(&str, &str)], symlinks: &[(&str, &str)]) -> Repo {
        let root = std::env::temp_dir()
            .join("context9-test-repos")
            .join(laravel::str::ulid().to_string());
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        for (path, content) in files {
            let file = work.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
        for (path, target) in symlinks {
            std::os::unix::fs::symlink(target, work.join(path)).unwrap();
        }
        git(&work, &["add", "-A"]);
        git(
            &work,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-q",
                "-m",
                "init",
            ],
        );
        let path = root.join("repo.git");
        git(&root, &["clone", "-q", "--bare", "work", "repo.git"]);
        git(&path, &["config", "uploadpack.allowFilter", "true"]);
        Repo { path }
    }

    pub fn url(&self) -> String {
        format!("file://{}", self.path.display())
    }

    pub fn head(&self) -> String {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&self.path)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.path.parent().unwrap());
    }
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git").args(args).current_dir(dir).status().unwrap();
    assert!(status.success(), "git {args:?} failed");
}
