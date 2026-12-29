//! `openlens-cli impact` (#1089, D-247): the impact of a change before its
//! merge. It reads the changed files from git and asks the server which
//! features they touch, who uses them and what to read first once it
//! ships (`releases.impact`, a read token). The app's CI posts the
//! Markdown itself. `openlens-cli release` records the same against the
//! commit it ships ([`arm`], a write token).

use std::process::Command as Git;

use serde_json::{Value, json};

use crate::{Body, Client, api_error, out, query_value};

/// Files sent at most: what the server matches in one call.
const MAX_FILES: usize = openlens_featuremap::MAX_CHANGED_FILES;

/// The arguments of `openlens-cli impact`.
#[derive(clap::Args, Debug)]
pub(crate) struct ImpactArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The branch or commit the change is merged into, such as
    /// `origin/main`. The files are those changed since the two parted.
    #[arg(long)]
    base: String,
    /// The branch or commit of the change.
    #[arg(long, default_value = "HEAD")]
    head: String,
    /// The environment to read (production when absent).
    #[arg(long)]
    env: Option<String>,
    /// Print Markdown for the pull request instead of JSON.
    #[arg(long)]
    markdown: bool,
    /// Also record it against the head commit, for the release that ships
    /// that commit. Needs a write token; `openlens-cli release` does it by
    /// itself.
    #[arg(long)]
    record: bool,
}

/// Run `git` with `args` in the current directory: its output, or why not.
fn git(args: &[&str]) -> Result<Vec<u8>, String> {
    let o = Git::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if o.status.success() {
        Ok(o.stdout)
    } else {
        Err(String::from_utf8_lossy(&o.stderr).trim().to_owned())
    }
}

/// The commit `name` stands for. A name git would read as an option is
/// refused before git sees it.
fn commit_of(name: &str) -> Result<String, String> {
    if name.is_empty() || name.starts_with('-') {
        return Err(format!("`{name}` is not a branch or a commit"));
    }
    let raw = git(&["rev-parse", "--verify", &format!("{name}^{{commit}}")]).map_err(|e| {
        format!(
            "git cannot read `{name}` here (run in the app's checkout, with its history: \
             actions/checkout needs fetch-depth: 0): {e}"
        )
    })?;
    let sha = String::from_utf8_lossy(&raw).trim().to_owned();
    if sha.len() >= 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(sha)
    } else {
        Err(format!("git gave no commit for `{name}`"))
    }
}

/// The files of `git diff -z`. A name that is not UTF-8 is kept as close
/// as it can be.
fn names(raw: &[u8]) -> Vec<String> {
    raw.split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .collect()
}

/// The files `range` changes, from the repository root. A renamed file
/// counts under both names, so the feature it left is seen too.
fn changed(range: &str) -> Result<Vec<String>, String> {
    git(&["diff", "--name-only", "-z", "--no-renames", range, "--"])
        .map(|raw| names(&raw))
        .map_err(|e| format!("git cannot compare {range}: {e}"))
}

/// The request's body, and how many files it leaves out.
fn body(files: &[String], env: Option<&str>) -> (Body, usize) {
    let sent: Vec<&String> = files.iter().take(MAX_FILES).collect();
    let left = files.len() - sent.len();
    (
        Body::Json(json!({ "paths": sent, "environment": env })),
        left,
    )
}

/// Say in `v` how many changed files it leaves out, when it does.
fn left_out(v: &mut Value, left: usize) {
    if left > 0
        && let Some(o) = v.as_object_mut()
    {
        o.insert("files_left_out".into(), json!(left));
    }
}

fn record(
    c: &Client,
    project: &str,
    commit: &str,
    env: Option<&str>,
    files: &[String],
) -> Result<Value, String> {
    let path = format!(
        "/api/projects/{}/impact/{}",
        query_value(project),
        query_value(commit)
    );
    let (sent, left) = body(files, env);
    let (status, mut v) = c.call("PUT", &path, Some(sent))?;
    if status == 200 {
        if let Some(armed) = v.get_mut("armed") {
            left_out(armed, left);
        }
        Ok(v)
    } else {
        Err(format!(
            "the impact was not recorded: {}",
            api_error(status, &v)
        ))
    }
}

/// `openlens-cli impact`.
pub(crate) fn run(c: &Client, a: &ImpactArgs) -> Result<bool, String> {
    let (base, head) = (commit_of(&a.base)?, commit_of(&a.head)?);
    let files = changed(&format!("{base}...{head}"))?;
    if files.is_empty() {
        let text = "This change has no file, so it touches no feature.";
        if a.markdown {
            println!("### OpenLens: impact of this change\n\n{text}");
        } else {
            out(&json!({ "state": "no_feature", "summary": text, "files": 0 }));
        }
        return Ok(true);
    }
    let path = format!("/api/projects/{}/impact", query_value(&a.project));
    let (sent, left) = body(&files, a.env.as_deref());
    let (status, mut v) = c.call("POST", &path, Some(sent))?;
    if status != 200 {
        return Err(format!(
            "the impact could not be read: {}",
            api_error(status, &v)
        ));
    }
    let cut = format!("Only the first {MAX_FILES} changed files were read, {left} were left out.");
    if left > 0 {
        eprintln!("{cut}");
    }
    left_out(&mut v, left);
    if a.record {
        let kept = record(c, &a.project, &head, a.env.as_deref(), &files)?;
        v["recorded"] = kept;
    }
    if a.markdown {
        println!("{}", v["markdown"].as_str().unwrap_or_default());
        if left > 0 {
            println!("\n{cut}");
        }
    } else {
        out(&v);
    }
    Ok(true)
}

/// Record the impact of the release `from..commit` against `commit`, from
/// the git checkout: what `openlens-cli release` reports. The release is
/// recorded whatever happens here, so a failure is only said.
pub(crate) fn arm(c: &Client, project: &str, from: &str, commit: &str, env: &str) -> Value {
    let armed = commit_of(from)
        .and_then(|f| Ok((f, commit_of(commit)?)))
        .and_then(|(f, to)| changed(&format!("{f}..{to}")))
        .and_then(|files| {
            if files.is_empty() {
                return Err(format!("no file changed in {from}..{commit}"));
            }
            record(c, project, commit, Some(env), &files)
        });
    match armed {
        Ok(v) => v["armed"].clone(),
        Err(e) => json!({ "not_recorded": e }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ref_that_reads_as_an_option_never_reaches_git() {
        for bad in ["", "--output=x", "-O"] {
            assert!(
                commit_of(bad).unwrap_err().contains("is not a branch"),
                "{bad}"
            );
        }
    }

    #[test]
    fn names_are_split_on_nul_whatever_they_hold() {
        assert_eq!(
            names(b"src/a.rs\0with space\nand line.ts\0\0"),
            ["src/a.rs", "with space\nand line.ts"]
        );
        assert!(names(b"").is_empty());
    }

    /// A release of more files than the server reads: its impact says that
    /// it is from a part of them.
    #[test]
    fn a_recorded_impact_says_how_many_files_it_leaves_out() {
        let files: Vec<String> = (0..=MAX_FILES).map(|n| format!("f{n}.rs")).collect();
        let armed = || Some((200, json!({ "armed": { "commit": "abc" } }).to_string()));
        let (c, _) = crate::http_tests::scripted(vec![armed(), armed()]);
        let v = record(&c, "p", "abc", None, &files).unwrap();
        assert_eq!(v["armed"], json!({ "commit": "abc", "files_left_out": 1 }));
        let v = record(&c, "p", "abc", None, &files[1..]).unwrap();
        assert_eq!(v["armed"], json!({ "commit": "abc" }));
    }

    /// A real repository: main moved on after the branch, and the branch
    /// renamed a file. Only the branch's files are read, both names of it.
    #[test]
    fn the_files_of_a_branch_are_its_own_and_a_rename_counts_twice() {
        let dir = tempfile::tempdir().unwrap();
        let at = |args: &[&str]| {
            let o = Git::new("git")
                .current_dir(dir.path())
                .args(["-c", "user.name=t", "-c", "user.email=t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(o.status.success(), "{args:?}: {o:?}");
            o.stdout
        };
        let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
        at(&["init", "-q", "-b", "main"]);
        write("a.rs", "one\ntwo\nthree\n");
        at(&["add", "."]);
        at(&["commit", "-q", "-m", "one"]);
        at(&["checkout", "-q", "-b", "change"]);
        at(&["mv", "a.rs", "b.rs"]);
        at(&["commit", "-q", "-m", "rename"]);
        at(&["checkout", "-q", "main"]);
        write("main-only.rs", "x");
        at(&["add", "."]);
        at(&["commit", "-q", "-m", "two"]);
        let raw = at(&[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "main...change",
            "--",
        ]);
        assert_eq!(names(&raw), ["a.rs", "b.rs"]);
    }
}
