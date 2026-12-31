use std::path::{Path, PathBuf};

use super::isolated;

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

    /// Commits `files` on a new branch `name` off `main` and pushes it; returns its commit.
    pub fn branch(&self, name: &str, files: &[(&str, &str)]) -> String {
        let work = self.work();
        git(&work, &["checkout", "-q", "-b", name]);
        for (path, content) in files {
            std::fs::write(work.join(path), content).unwrap();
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
                name,
            ],
        );
        let sha = rev_parse(&work, "HEAD");
        git(&work, &["checkout", "-q", "main"]);
        git(&work, &["push", "-q", &self.path.to_string_lossy(), name]);
        sha
    }

    /// An annotated tag `name` on `main`, pushed; returns the tag object's id.
    pub fn annotated_tag(&self, name: &str) -> String {
        let work = self.work();
        git(
            &work,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "tag",
                "-a",
                name,
                "-m",
                name,
            ],
        );
        git(&work, &["push", "-q", &self.path.to_string_lossy(), name]);
        rev_parse(&work, name)
    }

    /// A lightweight tag `name` on `main`, pushed; returns its commit.
    pub fn tag(&self, name: &str) -> String {
        let work = self.work();
        git(&work, &["tag", name]);
        git(&work, &["push", "-q", &self.path.to_string_lossy(), name]);
        rev_parse(&work, name)
    }

    /// Writes `files` in a new commit on `main` and pushes it; returns the commit. A file whose
    /// content is empty is deleted.
    pub fn advance(&self, files: &[(&str, &str)]) -> String {
        let work = self.work();
        for (path, content) in files {
            let file = work.join(path);
            if content.is_empty() {
                std::fs::remove_file(file).unwrap();
            } else {
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, content).unwrap();
            }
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
                "advance",
            ],
        );
        git(&work, &["push", "-q", &self.path.to_string_lossy(), "main"]);
        rev_parse(&work, "HEAD")
    }

    fn work(&self) -> PathBuf {
        self.path.parent().unwrap().join("work")
    }

    pub fn head(&self) -> String {
        let output = isolated::command("git")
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

pub fn rev_parse(dir: &Path, name: &str) -> String {
    let output = isolated::command("git")
        .args(["rev-parse", name])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn git(dir: &Path, args: &[&str]) {
    let status = isolated::command("git").args(args).current_dir(dir).status().unwrap();
    assert!(status.success(), "git {args:?} failed");
}
