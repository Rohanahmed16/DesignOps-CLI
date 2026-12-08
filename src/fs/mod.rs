//! Workspace-scoped file operations: create, read, delete, and line edits.
//!
//! Every path is resolved against the workspace root and may never escape it.
//! Boundary violations (`..`, absolute paths outside the root, symlinks
//! pointing out) are rejected *before* any I/O happens.
//!
//! Edits are line-granular on purpose: [`Workspace::edit_line`] rewrites only
//! the bytes of the line you named — the rest of the file is left untouched,
//! instead of being recreated from scratch.

use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

/// A folder on disk the CLI is allowed to touch.
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    /// Bind to `root`, canonicalizing it so boundary checks are exact.
    pub fn new(root: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            root: root.into().canonicalize()?,
        })
    }

    /// Bind to the process working directory.
    pub fn current() -> io::Result<Self> {
        Self::new(std::env::current_dir()?)
    }

    /// The canonical workspace root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a user-supplied path against the root.
    ///
    /// Relative paths are joined onto the root; `..`/`.` are normalized and
    /// any attempt to climb above the root is rejected. Absolute paths are
    /// allowed only when they already live inside the root. Symlinks that
    /// resolve outside the root are rejected too.
    pub fn resolve(&self, path: &str) -> io::Result<PathBuf> {
        if path.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty path — give a path inside the workspace",
            ));
        }

        let raw = Path::new(path);
        let joined = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            self.root.join(raw)
        };

        // Lexical normalization: drop `.` and refuse to climb past the root.
        let mut clean = PathBuf::new();
        for comp in joined.components() {
            match comp {
                Component::CurDir => {}
                Component::ParentDir => {
                    if !clean.pop() {
                        return Err(self.boundary(path));
                    }
                }
                other => clean.push(other.as_os_str()),
            }
        }
        if !clean.starts_with(&self.root) {
            return Err(self.boundary(path));
        }

        // Catch symlinks whose target lives outside the workspace.
        if let Ok(real) = clean.canonicalize()
            && !real.starts_with(&self.root)
        {
            return Err(self.boundary(path));
        }

        Ok(clean)
    }

    fn boundary(&self, path: &str) -> io::Error {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{path:?} is outside the workspace boundary ({})",
                self.root.display()
            ),
        )
    }

    /// Create a file (plus any missing parent folders) inside the workspace.
    ///
    /// Refuses to clobber an existing file — edit it with
    /// [`Workspace::edit_line`] instead.
    pub fn create_file(&self, path: &str, content: &str) -> io::Result<PathBuf> {
        let full = self.resolve(path)?;
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&full)
            .map_err(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!(
                            "{} already exists — use /edit to change a line of it",
                            full.display()
                        ),
                    )
                } else {
                    e
                }
            })?;
        file.write_all(content.as_bytes())?;
        Ok(full)
    }

    /// Read a workspace file as UTF-8 text.
    pub fn read_file(&self, path: &str) -> io::Result<String> {
        let full = self.resolve(path)?;
        std::fs::read_to_string(full)
    }

    /// Delete a single workspace file. Directories are refused.
    pub fn delete_file(&self, path: &str) -> io::Result<()> {
        let full = self.resolve(path)?;
        if full.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to delete a directory — files only",
            ));
        }
        std::fs::remove_file(full)
    }

    /// Replace line `line_no` (1-based) with `new_line`.
    ///
    /// Only that line is rewritten: bytes before the line are never touched,
    /// and the tail after it is shifted by the length difference. Returns the
    /// previous text of the line so callers can show a diff or undo.
    pub fn edit_line(&self, path: &str, line_no: usize, new_line: &str) -> io::Result<String> {
        if line_no == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "lines are numbered from 1",
            ));
        }
        if new_line.contains(['\n', '\r']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a line edit may not contain a newline — edit one line at a time",
            ));
        }

        let full = self.resolve(path)?;
        let mut file = OpenOptions::new().read(true).write(true).open(&full)?;

        let mut buf = Vec::new();
        file.read_to_end(&mut buf)?;
        let (start, content_end, line_end) = line_range(&buf, line_no)?;

        // Preserve the original line terminator (LF or CRLF).
        let terminator = &buf[content_end..line_end];
        let old_line = String::from_utf8_lossy(&buf[start..content_end]).into_owned();

        let new_bytes = new_line.as_bytes();
        if new_bytes.len() == content_end - start {
            // Same length: a pure in-place write, the tail never moves.
            file.seek(SeekFrom::Start(start as u64))?;
            file.write_all(new_bytes)?;
        } else {
            let tail = &buf[line_end..];
            file.seek(SeekFrom::Start(start as u64))?;
            file.write_all(new_bytes)?;
            file.write_all(terminator)?;
            file.write_all(tail)?;
            file.set_len((start + new_bytes.len() + terminator.len() + tail.len()) as u64)?;
        }
        file.flush()?;

        Ok(old_line)
    }
}

/// Byte range of a 1-based line: `(content_start, content_end, line_end)`,
/// where `line_end` includes the line terminator.
fn line_range(buf: &[u8], line_no: usize) -> io::Result<(usize, usize, usize)> {
    let total_lines = buf.iter().filter(|&&b| b == b'\n').count() + usize::from(!buf.is_empty());
    if line_no > total_lines {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("line {line_no} is past the end (file has {total_lines} lines)"),
        ));
    }

    let mut start = 0;
    for _ in 1..line_no {
        start = buf[start..].iter().position(|&b| b == b'\n').map_or(buf.len(), |i| start + i + 1);
    }
    let rel_end = buf[start..]
        .iter()
        .position(|&b| b == b'\n')
        .unwrap_or(buf.len() - start);
    let line_end = start + rel_end;
    let content_end = if line_end > start && buf[line_end - 1] == b'\r' {
        line_end - 1
    } else {
        line_end
    };
    Ok((start, content_end, line_end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    /// Fresh temp workspace per test (no external crate needed).
    fn temp_workspace() -> Workspace {
        let dir = std::env::temp_dir().join(format!(
            "designops-fs-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::new(dir).unwrap()
    }

    #[test]
    fn create_then_read_roundtrip() {
        let ws = temp_workspace();
        ws.create_file("notes/hello.txt", "hello\nworld").unwrap();
        assert_eq!(ws.read_file("notes/hello.txt").unwrap(), "hello\nworld");
    }

    #[test]
    fn create_refuses_to_clobber() {
        let ws = temp_workspace();
        ws.create_file("a.txt", "one").unwrap();
        let err = ws.create_file("a.txt", "two").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(ws.read_file("a.txt").unwrap(), "one");
    }

    #[test]
    fn boundaries_reject_escaping_paths() {
        let ws = temp_workspace();
        for bad in ["../escape.txt", "a/../../escape.txt", "..", ""] {
            let err = ws.resolve(bad).unwrap_err();
            assert!(
                matches!(
                    err.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidInput
                ),
                "{bad:?} should be rejected, got {err:?}"
            );
        }
        // A path that stays inside is fine.
        assert!(ws.resolve("a/../b.txt").is_ok());
    }

    #[test]
    fn absolute_path_outside_root_is_rejected() {
        let ws = temp_workspace();
        let outside = std::env::temp_dir().join("designops-outside-target.txt");
        let err = ws.resolve(&outside.to_string_lossy()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn edit_line_changes_only_that_line() {
        let ws = temp_workspace();
        ws.create_file("code.rs", "fn a() {}\nfn b() {}\nfn c() {}\n").unwrap();

        let old = ws.edit_line("code.rs", 2, "fn b() { /* fixed */ }").unwrap();
        assert_eq!(old, "fn b() {}");

        assert_eq!(
            ws.read_file("code.rs").unwrap(),
            "fn a() {}\nfn b() { /* fixed */ }\nfn c() {}\n"
        );
    }

    #[test]
    fn edit_line_handles_crlf_and_length_changes() {
        let ws = temp_workspace();
        ws.create_file("win.txt", "one\r\ntwo\r\nthree").unwrap();

        // Shorter replacement keeps CRLF.
        ws.edit_line("win.txt", 2, "2").unwrap();
        assert_eq!(ws.read_file("win.txt").unwrap(), "one\r\n2\r\nthree");

        // Longer replacement shifts the tail, terminator preserved.
        ws.edit_line("win.txt", 3, "three!!!").unwrap();
        assert_eq!(ws.read_file("win.txt").unwrap(), "one\r\n2\r\nthree!!!");
    }

    #[test]
    fn edit_line_rejects_bad_input() {
        let ws = temp_workspace();
        ws.create_file("f.txt", "only one line").unwrap();

        assert!(ws.edit_line("f.txt", 0, "x").is_err());
        assert!(ws.edit_line("f.txt", 2, "x").is_err());
        assert!(ws.edit_line("f.txt", 1, "two\nlines").is_err());
        assert_eq!(ws.read_file("f.txt").unwrap(), "only one line");
    }

    #[test]
    fn delete_file_removes_but_refuses_directories() {
        let ws = temp_workspace();
        ws.create_file("gone.txt", "bye").unwrap();
        ws.delete_file("gone.txt").unwrap();
        assert!(!ws.root().join("gone.txt").exists());

        std::fs::create_dir_all(ws.root().join("sub")).unwrap();
        let err = ws.delete_file("sub").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
}
