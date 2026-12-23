//! Reads of files from untrusted checkouts and fetches: regular files only, and bounded.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// The file's bytes. Fails without reading on a symlink, FIFO, device or directory, and when the
/// file holds more than `max` bytes.
pub fn read_bounded(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let bytes = read_head(path, max.saturating_add(1))?;
    if bytes.len() as u64 > max {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("file is larger than {max} bytes"),
        ));
    }
    Ok(bytes)
}

/// Like [`read_bounded`], but returns the first `max` bytes of a larger file.
pub fn read_head(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    regular(&std::fs::symlink_metadata(path)?)?;
    let file = File::open(path)?;
    // The path could have been swapped after the first check; this one is on the open file, so it
    // refuses a FIFO or device swapped in. A symlink to a regular file swapped in would be followed:
    // nothing can make one, as checkouts write no symlinks and fetched pages are files we write.
    regular(&file.metadata()?)?;
    let mut bytes = Vec::new();
    file.take(max).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The total size of the regular files under `dir`; symlinks are neither followed nor counted.
pub fn dir_size(dir: &Path) -> io::Result<u64> {
    let mut total = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                total += entry.metadata()?.len();
            }
        }
    }
    Ok(total)
}

fn regular(metadata: &std::fs::Metadata) -> io::Result<()> {
    if metadata.file_type().is_file() {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"))
    }
}
