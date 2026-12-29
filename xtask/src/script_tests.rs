//! Runs the shell tests of the release scripts and of the recipes in
//! `deploy/` (`scripts/tests/*.sh`), so that the gate covers them. They need
//! the GNU tools, bash, git, jq and python3.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[test]
fn the_shell_tests_pass() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/tests");
    let mut tests: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "sh"))
        .collect();
    tests.sort();
    assert!(!tests.is_empty(), "no test in {}", dir.display());
    // All at once: each has a temporary directory of its own.
    let running: Vec<_> = tests
        .iter()
        .map(|t| {
            Command::new("bash")
                .arg(t)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let mut failed = String::new();
    for (t, child) in tests.iter().zip(running) {
        let out = child.wait_with_output().unwrap();
        if !out.status.success() {
            failed.push_str(&format!(
                "{} ({}):\n{}{}\n",
                t.display(),
                out.status,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    assert!(failed.is_empty(), "{failed}");
}
