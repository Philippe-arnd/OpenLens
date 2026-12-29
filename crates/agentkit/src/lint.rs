//! `features lint`: the map is valid, and it matches the app's code.

use std::path::Path;

use serde_json::{Value, json};

const SKIP: &[&str] = &[
    "node_modules",
    ".git",
    "target",
    "dist",
    "build",
    ".next",
    "vendor",
    "coverage",
];
const EXT: &[&str] = &[
    "html", "htm", "js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx", "vue", "svelte", "astro",
    "erb", "haml", "slim", "py", "rb", "php", "ex", "exs", "heex", "eex", "jinja", "j2", "twig",
    "blade", "hbs", "mustache", "rs", "go", "cs", "cshtml",
];
const MAX_FILES: usize = 20_000;
/// What the lint cannot see (#988): clicked elements with no
/// `data-feature` show only in usage.
const CLICKS: &str = "this lint reads the code, not usage: clicked buttons with no data-feature, counted for their page's feature, are listed with their author labels (aria-label, title) by map_health (finding `fallback`, `openlens-cli features lint --live`)";
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Collect the text of the app's source files, `max` of them at most.
/// Also whether there were more.
fn scan(root: &Path, max: usize) -> (String, bool) {
    let mut out = String::new();
    let mut stack = vec![root.to_path_buf()];
    let mut files = 0;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if !SKIP.contains(&name.as_str()) && !name.starts_with('.') {
                    stack.push(p);
                }
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| EXT.contains(&x))
                && e.metadata().is_ok_and(|m| m.len() <= MAX_FILE_BYTES)
            {
                files += 1;
                if files > max {
                    return (out, true);
                }
                if let Ok(t) = std::fs::read_to_string(&p) {
                    out.push_str(&t);
                    out.push('\n');
                }
            }
        }
    }
    (out, false)
}

/// Whether `code` holds `name` as a quoted string: `"name"`, `'name'` or
/// `` `name` ``.
fn sent(code: &str, name: &str) -> bool {
    ['"', '\'', '`']
        .iter()
        .any(|q| code.contains(&format!("{q}{name}{q}")))
}

/// Issues per level: (errors, warnings, info). `info` is worth a look
/// and never needs fixing (#1077).
fn counts(issues: &[Value]) -> (usize, usize, usize) {
    let n = |level: &str| issues.iter().filter(|i| i["level"] == level).count();
    (n("error"), n("warning"), n("info"))
}

/// The lint of the map alone, when the code cannot be read (the HTTP MCP
/// endpoint, #780): it says the code was not checked (rule 11).
pub(crate) fn lint_map(map_text: &str) -> Value {
    let parsed = openlens_featuremap::parse(map_text);
    let issues: Vec<Value> = parsed.issues.iter().map(|i| json!(i)).collect();
    let (errors, warnings, info) = counts(&issues);
    json!({ "valid": parsed.map.is_some(), "errors": errors, "warnings": warnings, "info": info, "issues": issues,
        "code_checked": false, "clicks": CLICKS,
        "note": "only the map was checked: this MCP server reads no file. Check it against the code with `openlens-cli features lint --src .` in the app's CI" })
}

/// Lint report as JSON. When the code has more files than are read, what
/// was not found may be in the others: it is listed under `not_found`,
/// with no warning.
pub fn lint(map_text: &str, src: &Path) -> Value {
    lint_first(map_text, src, MAX_FILES)
}

/// [`lint`], on the first `max` source files.
fn lint_first(map_text: &str, src: &Path, max: usize) -> Value {
    let parsed = openlens_featuremap::parse(map_text);
    let mut issues: Vec<Value> = parsed.issues.iter().map(|i| json!(i)).collect();
    let mut missing: Vec<Value> = Vec::new();
    let mut cut = false;
    if let Some(m) = &parsed.map {
        let (code, more) = scan(src, max);
        cut = more;
        for (i, f) in m.features.iter().enumerate() {
            let has_attr = code.contains(&format!("data-feature=\"{}\"", f.key))
                || code.contains(&format!("data-feature='{}'", f.key))
                || code.contains(&format!("feature(\"{}\"", f.key))
                || code.contains(&format!("feature('{}'", f.key));
            let route_found = f.entry.routes.iter().any(|r| {
                let stem = r
                    .split(':')
                    .next()
                    .unwrap_or(r)
                    .trim_end_matches('*')
                    .trim_end_matches('/');
                !stem.is_empty() && code.contains(stem)
            });
            if !has_attr && !route_found {
                missing.push(json!({ "level": "warning", "path": format!("features[{i}]"),
                    "message": format!("nothing in the code points to `{}`: add data-feature=\"{}\" to its main control or check its routes", f.key, f.key) }));
            }
            if let Some(s) = &f.success
                && !s.starts_with('$')
                && !code.contains(s.as_str())
            {
                missing.push(json!({ "level": "warning", "path": format!("features[{i}].success"),
                    "message": format!("`{s}` is never sent by the code: add openlens.track(\"{s}\") where the user gets value") }));
            }
            // Declared events (#1079): the name itself, quoted, so a
            // rename (`entry_saved` to `entry_save`) is not hidden by a
            // longer name that contains it. Properties are checked live.
            for (j, e) in f.events.iter().enumerate() {
                if !sent(&code, &e.name) {
                    missing.push(json!({ "level": "warning", "path": format!("features[{i}].events[{j}].name"),
                        "message": format!("`{}` is declared but no quoted `{}` is in the code: send it with openlens.track(\"{}\"), or drop it from the map if the app no longer sends it", e.name, e.name, e.name) }));
                }
            }
        }
    }
    if !cut {
        issues.append(&mut missing);
    }
    let (errors, warnings, info) = counts(&issues);
    let mut report = json!({ "valid": parsed.map.is_some(), "errors": errors, "warnings": warnings, "info": info, "issues": issues, "clicks": CLICKS });
    if cut {
        report["code_cut"] = json!(true);
        report["not_found"] = missing.iter().map(|i| i["path"].clone()).collect();
        report["note"] = json!(format!(
            "only the first {max} source files were read and there are more: `not_found` lists what is not in those, with no warning since it may be in the others. Give the app's own folder as `src` to check all of it"
        ));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_references_silence_warnings_and_missing_ones_raise_them() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("app.tsx"),
            r#"<button data-feature="export">x</button>"#,
        )
        .unwrap();
        // ES module servers (.mjs) are app code too.
        std::fs::write(
            dir.path().join("server.mjs"),
            r#"openlens.track("exported")"#,
        )
        .unwrap();
        std::fs::create_dir(dir.path().join("node_modules")).unwrap();
        std::fs::write(
            dir.path().join("node_modules/x.js"),
            r#"data-feature="ghost""#,
        )
        .unwrap();
        let map = "roles:\n  - key: a\n    match: [a]\nfeatures:\n  - key: export\n    name: Export\n    success: exported\n    entry: { selectors: ['[data-feature=\"export\"]'] }\n  - key: ghost\n    name: Ghost\n    success: haunted\n    entry: { selectors: ['[data-feature=\"ghost\"]'] }\n";
        let r = lint(map, dir.path());
        let paths: Vec<_> = r["issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["path"].as_str().unwrap().to_owned())
            .collect();
        assert!(
            !paths.iter().any(|p| p.starts_with("features[0]")),
            "export is wired: {paths:?}"
        );
        assert!(
            paths.contains(&"features[1]".to_owned()),
            "node_modules is not the app's code"
        );
        assert!(paths.contains(&"features[1].success".to_owned()));
    }

    /// What is in a file that was not read is not said to be missing.
    #[test]
    fn a_scan_that_stops_early_says_so_and_warns_about_nothing_unread() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..4 {
            std::fs::write(dir.path().join(format!("{i}.ts")), "// nothing here").unwrap();
        }
        let map = "features:\n  - key: export\n    name: Export\n    success: exported\n    entry: { selectors: ['[data-feature=\"export\"]'] }\n";
        let about = |r: &Value| {
            let issues = r["issues"].as_array().unwrap();
            let paths = issues.iter().filter_map(|i| i["path"].as_str());
            paths.filter(|p| p.starts_with("features[0]")).count()
        };
        let whole = lint_first(map, dir.path(), 4);
        assert!(whole.get("code_cut").is_none(), "{whole}");
        let warned = whole["warnings"].as_u64().unwrap();
        assert!(about(&whole) >= 2 && warned >= 2, "{whole}");

        let cut = lint_first(map, dir.path(), 3);
        assert_eq!(cut["code_cut"], true, "{cut}");
        assert_eq!(cut["warnings"].as_u64().unwrap(), warned - 2, "{cut}");
        assert_eq!(
            cut["not_found"],
            json!(["features[0]", "features[0].success"])
        );
        assert!(cut["note"].as_str().unwrap().contains("first 3"), "{cut}");
    }

    #[test]
    fn a_declared_event_must_be_sent_by_its_own_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("app.ts"),
            r#"openlens.track('entry_saved'); openlens.track(`entry_tagged`, { tag_count })"#,
        )
        .unwrap();
        let with = |name: &str| {
            let map = format!(
                "features:\n  - key: write\n    name: Write\n    entry: {{ routes: ['/write'] }}\n    events:\n      - name: {name}\n"
            );
            let r = lint(&map, dir.path());
            r["issues"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["path"] == "features[0].events[0].name")
        };
        assert!(!with("entry_saved"));
        assert!(!with("entry_tagged"));
        // A shorter name inside the one the code sends is not sent.
        assert!(with("entry_save"));
    }
}
