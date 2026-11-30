//! The tools that read the app's files (#780). Over stdio, a path under
//! `--automation-read-root`. Over HTTP (`/mcp`) the server reads no file
//! (AGENTS.md rule 15): the map's text comes as `content`, and the lint
//! checks the map only, and says so.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// What an HTTP server answers to a file path.
const NO_FILES: &str =
    "this MCP server reads no file: pass the text of openlens.features.yaml as `content`";

/// The largest map accepted as `content` (the server's limit for a map).
const MAX_CONTENT: usize = 1024 * 1024;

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
    let file = readable(root, &file)?;
    std::fs::read_to_string(&file).map_err(|e| e.to_string())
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
