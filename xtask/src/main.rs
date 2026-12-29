//! Repository automation.
//!
//! - `cargo xtask ci [--heavy|--checks]`: everything CI runs (fmt, clippy,
//!   tests with cargo-nextest when installed, doctests, layers, deny);
//!   `--heavy` adds the heavy tests, `--checks` leaves every test out.
//! - `cargo xtask layers`: check crate layering against `src/layers.rs`.
//! - `cargo xtask demo <data-dir>`: write a realistic synthetic app (300
//!   users, planted patterns) into the `default` project of a data dir, to
//!   look at the board: `OPENLENS_DATA_DIR=<data-dir> cargo run -p openlens`.
//! - `cargo xtask demo-site <dir> [--bin PATH]`: the same data set as a
//!   static, read-only site crawled from the real server (#304).
//! - `cargo xtask bench <url> <key>`: ingestion load test (docs/benchmarks.md).
//! - `cargo xtask bench-gen <data-dir> [--events N] [--users N] [--profile realistic|persona]`: a large
//!   synthetic app (63 M events over 90 days by default) for scale runs (#321),
//!   its closed days rolled up unless `--no-rollups` (D-046).
//! - `cargo xtask disk-use <data-dir>`: what a data dir takes on the disk, by
//!   folder and, for the events, by column (#1194).
//! - `cargo xtask crash [--secs N] [--kills N] [--seed N]`: SIGKILL the real
//!   server while it ingests, and check no acknowledged event is lost or
//!   stored twice (#331).
//! - `cargo xtask env-docs`: every `OPENLENS_*` variable the server reads is
//!   in docs/configuration.md (#318; part of `ci`).
//! - `cargo xtask sql-guard`: quotes are escaped by openlens-sqlgen only
//!   (#310; part of `ci`).
//! - `cargo xtask file-length`: no Rust file above 1,000 lines (#307; part
//!   of `ci`).
//! - `cargo xtask server-sql`: no SQL in `crates/server/src`, queries live
//!   in the engine (#509, D-058; part of `ci`).

mod bench;
mod bench_gen;
mod crash;
mod demo_site;
mod disk_use;
mod env_docs;
mod file_length;
mod layers;
#[cfg(all(test, target_os = "linux"))]
mod script_tests;
mod server_sql;
mod sql_guard;

use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let task = std::env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "ci" => match std::env::args().nth(2).as_deref() {
            None => ci(Some(false)),
            Some("--heavy") => ci(Some(true)),
            Some("--checks") => ci(None),
            Some(other) => Err(format!("unknown option {other}: --heavy or --checks")),
        },
        "layers" => check_layers(),
        "demo" => demo(std::env::args().nth(2)),
        "demo-site" => demo_site::demo_site(&std::env::args().skip(2).collect::<Vec<_>>()),
        "bench" => bench::bench(&std::env::args().skip(2).collect::<Vec<_>>()),
        "bench-gen" => bench_gen::bench_gen(&std::env::args().skip(2).collect::<Vec<_>>()),
        "crash" => crash::crash(&std::env::args().skip(2).collect::<Vec<_>>()),
        "disk-use" => disk_use::disk_use(&std::env::args().skip(2).collect::<Vec<_>>()),
        "env-docs" => env_docs::check(),
        "file-length" => file_length::check(),
        "sql-guard" => sql_guard::check(),
        "server-sql" => server_sql::check(),
        _ => Err(
            "usage: cargo xtask <ci|layers|env-docs|file-length|sql-guard|server-sql|demo DIR|demo-site DIR|bench URL KEY|bench-gen DIR|disk-use DIR|crash [--secs N] [--kills N] [--seed N]>"
                .to_owned(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("xtask: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    eprintln!("xtask: running {program} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|e| format!("cannot start {program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} {} failed", args.join(" ")))
    }
}

/// The CI gate. `heavy` also runs the ignored tests (equivalence tests
/// that roll up every closed day): nightly and on release tags, so a pull
/// request waits 5 minutes at most. None runs no test: on a pull request,
/// other jobs run them at the same time (`parts` in ci.yml).
fn ci(heavy: Option<bool>) -> Result<(), String> {
    lockfile()?;
    run("cargo", &["fmt", "--all", "--check"])?;
    run(
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    if let Some(heavy) = heavy {
        tests(heavy)?;
    }
    check_layers()?;
    env_docs::check()?;
    file_length::check()?;
    sql_guard::check()?;
    server_sql::check()?;
    // cargo-deny is optional locally; CI installs it. Say so instead of
    // silently skipping.
    if Command::new("cargo")
        .args(["deny", "--version"])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        run("cargo", &["deny", "check", "licenses", "bans", "sources"])?;
    } else {
        eprintln!("xtask: cargo-deny not installed, licence check NOT run");
    }
    Ok(())
}

/// `Cargo.lock` matches the manifests (#765). The gate builds without
/// `--locked`, so a manifest change without its lockfile line passed it
/// and broke every `--locked` build on main (the release binaries and
/// the image, #762). `cargo metadata --locked` only resolves: no build.
fn lockfile() -> Result<(), String> {
    eprintln!("xtask: checking Cargo.lock is up to date");
    let out = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1"])
        .stdout(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot start cargo metadata: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "Cargo.lock is out of date with the manifests. Run `cargo update -w` \
         (or any plain `cargo build`) and commit Cargo.lock.\n{}",
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// The tests. cargo-nextest runs every test binary at once (each test in
/// its own process), where `cargo test` runs the binaries one after the
/// other: the two big integration binaries no longer queue (#691). nextest
/// does not run doctests, so they run apart. CI installs nextest; locally,
/// without it, the same tests run with `cargo test`, and the gate says so.
fn tests(heavy: bool) -> Result<(), String> {
    let nextest = Command::new("cargo")
        .args(["nextest", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if nextest {
        let mut args = vec!["nextest", "run", "--workspace", "--all-targets"];
        if heavy {
            args.extend(["--run-ignored", "all"]);
        }
        run("cargo", &args)?;
    } else {
        eprintln!(
            "xtask: cargo-nextest not installed (cargo install cargo-nextest --locked); \
             running the same tests with cargo test, one binary at a time (slower)"
        );
        let mut args = vec!["test", "--workspace", "--all-targets"];
        if heavy {
            args.extend(["--", "--include-ignored"]);
        }
        run("cargo", &args)?;
    }
    run("cargo", &["test", "--workspace", "--doc"])
}

fn check_layers() -> Result<(), String> {
    let out = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|e| format!("cannot run cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err("cargo metadata failed".to_owned());
    }
    let meta: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("bad cargo metadata: {e}"))?;
    let packages = meta["packages"]
        .as_array()
        .ok_or("cargo metadata has no packages")?;

    let mut errors = Vec::new();
    for pkg in packages {
        let name = pkg["name"].as_str().unwrap_or_default();
        let Ok(layer) = layers::layer_of(name) else {
            errors.push(format!("{name} is not registered in xtask/src/layers.rs"));
            continue;
        };
        for dep in pkg["dependencies"].as_array().into_iter().flatten() {
            let dep_name = dep["name"].as_str().unwrap_or_default();
            let Ok(dep_layer) = layers::layer_of(dep_name) else {
                continue; // external crate
            };
            let is_dev = dep["kind"].as_str() == Some("dev");
            match (layer, dep_layer) {
                (_, None) if is_dev => {}
                // Tooling (xtask, testkit) may use other tooling.
                (None, None) => {}
                (_, None) => errors.push(format!(
                    "{name} depends on test helper {dep_name} outside dev-dependencies"
                )),
                (Some(l), Some(d)) if d >= l => errors.push(format!(
                    "{name} (L{l}) depends on {dep_name} (L{d}): dependencies must be lower"
                )),
                _ => {}
            }
        }
    }
    if errors.is_empty() {
        eprintln!("xtask: layers ok ({} crates)", packages.len());
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

fn demo(dir: Option<String>) -> Result<(), String> {
    let dir = dir.ok_or("usage: cargo xtask demo <data-dir>")?;
    write_demo(std::path::Path::new(&dir))
}

/// The demo data set (300 users, planted patterns) in the `default` project.
fn write_demo(dir: &std::path::Path) -> Result<(), String> {
    let (mut w, _) = openlens_storage::Writer::open(dir, openlens_storage::FlushPolicy::default())
        .map_err(|e| e.to_string())?;
    let events = openlens_testkit::planted_dataset("default");
    w.append(&events).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())?;
    let meta = openlens_meta::Meta::open(&dir.join("meta.db")).map_err(|e| e.to_string())?;
    meta.ensure_default_project(None)
        .map_err(|e| e.to_string())?;
    eprintln!(
        "xtask: wrote {} demo events to {} (project default)",
        events.len(),
        dir.display()
    );
    Ok(())
}
