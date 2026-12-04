//! The tools that read the app's files (#780). Over stdio, a path under
//! `--automation-read-root`. Over HTTP (`/mcp`) the server reads no file
//! (AGENTS.md rule 15): the map's text comes as `content`, and the lint
//! checks the map only, and says so.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// What an HTTP server answers to a file path.
const NO_FILES: &str =
    "this MCP server reads no file: pass the text of openlens.features.yaml as `content`";

/// The largest map accepted as `content` (the server's limit for a map).
const MAX_CONTENT: usize = 1024 * 1024;

/// The largest file read under the read root (4 MiB).
pub(crate) const MAX_FILE: u64 = 4 * 1024 * 1024;

fn arg(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Resolve `path` (relative to the read root) and refuse anything outside
/// it, or anything at all without a root.
pub(crate) fn readable(root: Option<&Path>, path: &str) -> Result<PathBuf, String> {
    let Some(root) = root else {
        return Err(NO_FILES.into());
    };
    let canon = root
        .join(path)
        .canonicalize()
        .map_err(|e| format!("{path}: {e}"))?;
    if canon.starts_with(root) {
        Ok(canon)
    } else {
        Err(format!("{path} is outside the read root"))
    }
}

/// The map's text: `content`, or the file `file` under the read root.
pub(crate) fn map_text(root: Option<&Path>, args: &Value) -> Result<String, String> {
    if let Some(text) = arg(args, "content") {
        if text.len() > MAX_CONTENT {
            return Err("content is over 1 MB".into());
        }
        return Ok(text);
    }
    let Some(file) = arg(args, "file") else {
        return Err(if root.is_some() {
            "file (or content) is required".into()
        } else {
            NO_FILES.into()
        });
    };
    read_file(root, &file)
}

/// The text of the file `path` under the read root, at most [`MAX_FILE`].
/// The file is opened once, without following a symlink at its end, and the
/// opened file must be the one checked under the root: a link swapped in
/// between the check and the read cannot lead out of it.
pub(crate) fn read_file(root: Option<&Path>, path: &str) -> Result<String, String> {
    let canon = readable(root, path)?;
    let file = open_no_follow(&canon).map_err(|e| format!("{path}: {e}"))?;
    let meta = file.metadata().map_err(|e| format!("{path}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{path} is not a file"));
    }
    if !same_file(&meta, &canon).map_err(|e| format!("{path}: {e}"))? {
        return Err(format!("{path} changed while it was read"));
    }
    // A directory on the way swapped for a link would fool both checks
    // above (they follow it alike): where the opened file really is decides.
    if let (Some(root), Some(real)) = (root, opened_path(&file))
        && !real.starts_with(root)
    {
        return Err(format!("{path} is outside the read root"));
    }
    if meta.len() > MAX_FILE {
        return Err(format!("{path} is over 4 MiB"));
    }
    let mut text = String::new();
    file.take(MAX_FILE + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("{path}: {e}"))?;
    if text.len() as u64 > MAX_FILE {
        return Err(format!("{path} is over 4 MiB"));
    }
    Ok(text)
}

/// Open for reading. On unix, a symlink as the last component fails
/// (`O_NOFOLLOW`), and a FIFO does not block the open (`O_NONBLOCK`; it is
/// then refused as not a file).
#[cfg(unix)]
fn open_no_follow(path: &Path) -> std::io::Result<File> {
    use rustix::fs::{Mode, OFlags};
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let fd = rustix::fs::open(path, flags, Mode::empty())?;
    Ok(File::from(fd))
}

/// Where an opened file really is (Linux: `/proc/self/fd`); `None` where
/// that cannot be read.
#[cfg(target_os = "linux")]
fn opened_path(file: &File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()
}

#[cfg(not(target_os = "linux"))]
fn opened_path(_: &File) -> Option<PathBuf> {
    None
}

/// Open for reading (no `O_NOFOLLOW` here: [`same_file`] refuses a link).
#[cfg(not(unix))]
fn open_no_follow(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

/// Whether the opened file is the one now named `canon` (not a link to it).
#[cfg(unix)]
fn same_file(opened: &std::fs::Metadata, canon: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let named = std::fs::symlink_metadata(canon)?;
    Ok(opened.dev() == named.dev() && opened.ino() == named.ino())
}

/// Without inode numbers, at least refuse a name that is now a link.
#[cfg(not(unix))]
fn same_file(_: &std::fs::Metadata, canon: &Path) -> std::io::Result<bool> {
    Ok(!std::fs::symlink_metadata(canon)?.file_type().is_symlink())
}

/// `lint_feature_map`: the map, and the code under `src` when there is a
/// read root.
pub(crate) fn lint(root: Option<&Path>, args: &Value) -> Result<Value, String> {
    let text = map_text(root, args)?;
    let Some(root) = root else {
        return Ok(crate::lint::lint_map(&text));
    };
    let src = match arg(args, "src") {
        Some(p) => readable(Some(root), &p)?,
        None => root.to_path_buf(),
    };
    Ok(crate::lint::lint(&text, &src))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn without_a_root_no_path_is_read_and_content_is_linted_alone() {
        assert!(readable(None, "openlens.features.yaml").is_err());
        let err = map_text(None, &json!({"file": "/etc/passwd"})).unwrap_err();
        assert!(err.contains("`content`"), "{err}");
        let map = "features:\n  - key: home\n    name: Home\n    entry: { routes: ['/'] }\n";
        let r = lint(None, &json!({"content": map, "src": "/"})).unwrap();
        assert_eq!(r["valid"], true, "{r}");
        assert_eq!(r["code_checked"], false);
        assert!(r["note"].as_str().unwrap().contains("features lint --src"));
        let big = "x".repeat(MAX_CONTENT + 1);
        assert!(map_text(None, &json!({"content": big})).is_err());
    }
}
