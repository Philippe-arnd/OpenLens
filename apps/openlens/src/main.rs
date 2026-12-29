//! The OpenLens server binary: API, ingestion and UI in one process.
//!
//! Configuration is read from the environment:
//! - `OPENLENS_ADDR`: listen address (default `0.0.0.0:8686`).
//! - `OPENLENS_DATA_DIR`: data root (default `./data`).
//! - `OPENLENS_ADMIN_TOKEN`: admin token; generated and stored on first start
//!   when unset, with a single-use owner link in `<data>/owner-link.txt`
//!   (mode 0600) that `openlens owner-link` prints (D-144). A chosen one has
//!   at least [`MIN_ADMIN_TOKEN`] characters, or the server does not start
//!   (D-141).
//! - `OPENLENS_PROJECT_KEY`: when set and there is no project yet, a project
//!   `default` is created with this capture key (CI, demos, templates that
//!   want a key at once). Otherwise agents create projects (`init`).
//!
//! `openlens healthcheck` probes `/healthz` on the local port and exits 0 or 1;
//! the container image has no shell or curl, so the compose healthcheck uses it.
//!
//! `openlens backup <dest>` writes a consistent copy of the data dir to
//! `dest` (empty or new), safe while the server runs. In the container:
//! `docker exec <c> openlens backup /data/backups/2026-11-22`.
//! `openlens backup --into <dir> [--keep N]` names the copy after the UTC
//! time and keeps the newest N (7 by default): for scheduled jobs.
//!
//! Any other argument is refused: only `openlens` alone starts the server,
//! and only one server runs on a data directory (D-284, [`lock`]). The
//! subcommands above work beside it.

mod lock;
mod upgrade;

use std::process::ExitCode;

/// jemalloc with a short decay (`.cargo/config.toml`) gives memory back to
/// the OS soon after a large board, where glibc kept the peak (#418).
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

const DEFAULT_ADDR: &str = "0.0.0.0:8686";

/// The shortest admin token the server starts with (D-141).
const MIN_ADMIN_TOKEN: usize = 32;

/// Refuse a chosen admin token that is too short to resist guessing.
/// Unset or empty: a long one is generated.
fn check_admin_token(token: Option<&str>) -> Result<(), String> {
    match token {
        Some(t) if !t.is_empty() && t.chars().count() < MIN_ADMIN_TOKEN => Err(format!(
            "OPENLENS_ADMIN_TOKEN is too short ({} characters): use at least {MIN_ADMIN_TOKEN} \
             (for example `openssl rand -hex 24`), or unset it to have one generated (D-141)",
            t.chars().count()
        )),
        _ => Ok(()),
    }
}

const USAGE: &str = "\
usage:
  openlens                                 start the server
  openlens healthcheck                     exit 0 when the local server answers
  openlens owner-link                      print the first start's sign-in link
  openlens backup <dest-dir>               copy the data, safe while the server runs
  openlens backup --into <dir> [--keep N]  the same, named after the time, newest N kept
  openlens --version

The server reads its settings from the environment (OPENLENS_ADDR,
OPENLENS_DATA_DIR, OPENLENS_ADMIN_TOKEN and others): see docs/deploy/README.md.";

const BACKUP_USAGE: &str =
    "usage: openlens backup <dest-dir> | openlens backup --into <dir> [--keep N]";

/// What the first argument asks for.
#[derive(Debug, PartialEq, Eq)]
enum Command<'a> {
    Serve,
    Healthcheck,
    OwnerLink,
    Backup,
    Version,
    Help,
    Unknown(&'a str),
}

/// Only no argument at all starts the server: a typo must not start a
/// second one next to the first.
fn command(first: Option<&str>) -> Command<'_> {
    match first {
        None => Command::Serve,
        Some("healthcheck") => Command::Healthcheck,
        Some("owner-link") => Command::OwnerLink,
        Some("backup") => Command::Backup,
        Some("--version" | "-V") => Command::Version,
        Some("--help" | "-h") => Command::Help,
        Some(other) => Command::Unknown(other),
    }
}

fn main() -> ExitCode {
    match command(std::env::args().nth(1).as_deref()) {
        Command::Serve => {}
        Command::Healthcheck => return healthcheck(),
        Command::OwnerLink => return owner_link(),
        Command::Backup => return backup(&std::env::args().skip(2).collect::<Vec<_>>()),
        Command::Version => {
            println!("openlens {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::Help => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Command::Unknown(arg) => {
            eprintln!("openlens: unknown argument `{arg}`\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    // Declared before the runtime, so let go after it: the runtime waits for
    // the work that still writes, and the next server must wait for it too.
    let mut held = None;
    match tokio::runtime::Runtime::new() {
        Ok(rt) => rt.block_on(serve(&mut held)),
        Err(err) => {
            eprintln!("cannot start runtime: {err}");
            ExitCode::FAILURE
        }
    }
}

/// The data directory (`OPENLENS_DATA_DIR`).
fn data_dir() -> std::path::PathBuf {
    std::env::var("OPENLENS_DATA_DIR")
        .unwrap_or_else(|_| "./data".to_owned())
        .into()
}

/// The environment variable `name`, read as the server crate reads its own:
/// without the spaces and the newline a secret made with `echo` ends with,
/// and an empty one counts as not set.
fn env_var(name: &str) -> Option<String> {
    given(std::env::var(name).ok())
}

fn given(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// `openlens backup <dest-dir>`, or `--into <dir> [--keep N]`.
fn backup(args: &[String]) -> ExitCode {
    let data = data_dir();
    let dest = match args {
        [into, rest @ ..] if into == "--into" => return backup_rotate(&data, rest),
        [dest, ..] if !dest.starts_with('-') => dest,
        _ => {
            eprintln!("{BACKUP_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match openlens_server::backup::run(&data, std::path::Path::new(dest)) {
        Ok(n) => {
            println!("{{\"ok\":true,\"files\":{n},\"dest\":{dest:?}}}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("backup failed: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `openlens backup --into <dir> [--keep N]` (N defaults to 7).
fn backup_rotate(data: &std::path::Path, args: &[String]) -> ExitCode {
    let (into, keep) = match args {
        [into] => (into, Ok(7)),
        [into, flag, n] if flag == "--keep" => (into, n.parse::<usize>()),
        _ => {
            eprintln!("{BACKUP_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let Ok(keep) = keep else {
        eprintln!("--keep needs a number");
        return ExitCode::FAILURE;
    };
    let into = std::path::Path::new(into);
    if let Err(e) = std::fs::create_dir_all(into) {
        eprintln!("backup failed: {}: {e}", into.display());
        return ExitCode::FAILURE;
    }
    match openlens_server::backup::rotate(data, into, keep, chrono::Utc::now()) {
        Ok((dest, n, removed)) => {
            println!(
                "{{\"ok\":true,\"files\":{n},\"dest\":{:?},\"removed\":{}}}",
                dest.display().to_string(),
                removed.len()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("backup failed: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Probe the local `/healthz` endpoint without any HTTP client dependency.
fn healthcheck() -> ExitCode {
    use std::io::{Read, Write};
    use std::time::Duration;

    let addr = std::env::var("OPENLENS_ADDR").unwrap_or_else(|_| DEFAULT_ADDR.to_owned());
    let port = addr.rsplit(':').next().unwrap_or("8686");
    let probe = || -> std::io::Result<bool> {
        let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{port}"))?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut head = [0u8; 12];
        stream.read_exact(&mut head)?;
        Ok(head.ends_with(b" 200"))
    };
    match probe() {
        Ok(true) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

/// `openlens owner-link`: print the first start's owner link from
/// `<data>/owner-link.txt` (D-144). The image has no shell or `cat`, so
/// `docker exec <c> openlens owner-link` is how a container reads it.
fn owner_link() -> ExitCode {
    let path = openlens_server::secrets::owner_link_path(&data_dir());
    match std::fs::read_to_string(&path) {
        Ok(link) => {
            println!("{}", link.trim_end());
            ExitCode::SUCCESS
        }
        Err(_) => {
            eprintln!(
                "no owner link in {}: it was used, or this server never made one. Set OPENLENS_ADMIN_TOKEN and restart to sign in with a token you choose.",
                path.display()
            );
            ExitCode::FAILURE
        }
    }
}

/// Run the server until it is told to stop. The data directory's lock goes
/// to `held`, for the caller to keep until the process ends.
async fn serve(held: &mut Option<std::fs::File>) -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let admin_token = env_var("OPENLENS_ADMIN_TOKEN");
    if let Err(err) = check_admin_token(admin_token.as_deref()) {
        tracing::error!("{err}");
        return ExitCode::FAILURE;
    }
    let data_dir = data_dir();
    if let Err(err) = std::fs::create_dir_all(&data_dir) {
        tracing::error!(%err, "cannot open data directory");
        return ExitCode::FAILURE;
    }
    // Before anything reads or writes the data: opening it takes over the
    // write-ahead log, which another server may still be appending to. The
    // port comes next, for a directory that cannot be locked.
    *held = match lock::hold(&data_dir, lock::WAIT) {
        Ok(lock) => lock,
        Err(err) => {
            tracing::error!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let addr = std::env::var("OPENLENS_ADDR").unwrap_or_else(|_| DEFAULT_ADDR.to_owned());
    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(%addr, %err, "cannot bind listen address");
            return ExitCode::FAILURE;
        }
    };
    let state = match build_state(data_dir, admin_token) {
        Ok(s) => s,
        Err(err) => {
            tracing::error!(%err, "cannot open data directory");
            return ExitCode::FAILURE;
        }
    };
    tokio::spawn(openlens_server::background(state.clone()));
    tracing::info!(%addr, "openlens listening");

    let served = openlens_server::serve(
        listener,
        openlens_server::router(state.clone()),
        shutdown_signal(),
    )
    .await;
    match openlens_server::flush_now(&state) {
        Ok(n) => tracing::info!(n, "flushed buffered events on shutdown"),
        Err(err) => tracing::error!(%err, "final flush failed; events stay in the WAL"),
    }
    if let Err(err) = served {
        tracing::error!(%err, "server stopped with an error");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::warn!(%err, "cannot listen for ctrl-c");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(err) => {
                tracing::warn!(%err, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = term => {},
    }
}

fn build_state(
    data_dir: std::path::PathBuf,
    admin_token: Option<String>,
) -> Result<openlens_server::AppState, String> {
    use std::sync::{Arc, Mutex};

    // Before anything opens the data: refuse data from a newer release, and
    // back up when the version changed (#199).
    match upgrade::prepare(&data_dir, env!("CARGO_PKG_VERSION"))? {
        upgrade::Outcome::Upgraded { from, backup } => {
            tracing::info!(%from, to = env!("CARGO_PKG_VERSION"), %backup, "the version changed; backup taken first");
        }
        upgrade::Outcome::Fresh | upgrade::Outcome::Same => {}
    }
    let meta = openlens_meta::Meta::open(&data_dir.join("meta.db")).map_err(|e| e.to_string())?;
    // After the copy, and before anything else uses the store. It is no
    // reason not to start (D-370).
    match upgrade::rewrite_store(&meta, &data_dir, openlens_server::disk_space) {
        Ok(true) => tracing::info!("meta.db written again, without what was deleted from it"),
        Ok(false) => {}
        Err(err) => {
            tracing::warn!(%err, "meta.db could not be written again without what was deleted from it; the next start tries again");
        }
    }
    // #844 (D-134): write tokens a viewer owns read only now; say so once.
    if let Ok(n @ 1..) = meta.viewer_write_tokens() {
        tracing::info!(
            tokens = n,
            "write tokens owned by viewers now read only: make their owners App maintainers (Settings → Team) or revoke them"
        );
    }

    // Projects are created by agents (`openlens-cli init --name <app>`). A
    // deploy that wants a capture key ready at once (CI, a demo, a template)
    // sets OPENLENS_PROJECT_KEY, and gets a project "default" with that key.
    if let Some(key) = env_var("OPENLENS_PROJECT_KEY")
        && meta.projects().map_err(|e| e.to_string())?.is_empty()
    {
        let project = meta
            .ensure_default_project(Some(&key))
            .map_err(|e| e.to_string())?;
        tracing::info!(project = %project.id, "created the default project for OPENLENS_PROJECT_KEY");
    }
    let admin_token_hash = match admin_token {
        Some(t) => openlens_meta::sha256_hex(&t),
        None => {
            let (hash, generated) = meta.admin_token_hash().map_err(|e| e.to_string())?;
            if generated.is_some() {
                // The token itself never reaches the log (#342), nor does
                // the one-hour, single-use owner link: it goes to a file
                // only the server's user can read (D-144), and to the
                // terminal when there is one (a log collector is none).
                match meta.create_login_link_for(None, 3600) {
                    Ok(link) => {
                        // Same fallback as email sign-in: Coolify sets
                        // SERVICE_URL_OPENLENS (review of v0.3.0).
                        let base = openlens_server::fixed_public_url().unwrap_or_default();
                        let owner_link = format!("{base}/l/{link}");
                        match openlens_server::secrets::write_owner_link(&data_dir, &owner_link) {
                            Ok(file) => {
                                let file = file.display();
                                tracing::info!(%file, "generated admin token, stored hashed and never shown. A single-use owner link, valid 1 hour, is in this file, readable by the server's user only: print it with `openlens owner-link` (in a container: docker exec <container> openlens owner-link), open it, then create API tokens in Settings → API tokens (or set OPENLENS_ADMIN_TOKEN to choose your own token)");
                            }
                            Err(err) => {
                                tracing::error!(%err, "generated admin token, but the owner link file could not be written: set OPENLENS_ADMIN_TOKEN and restart");
                            }
                        }
                        if std::io::IsTerminal::is_terminal(&std::io::stderr()) {
                            eprintln!("Owner link (single use, expires in 1 hour): {owner_link}");
                        }
                    }
                    Err(err) => {
                        tracing::error!(%err, "generated admin token, but no owner link could be made: set OPENLENS_ADMIN_TOKEN and restart")
                    }
                }
            }
            hash
        }
    };

    let (writer, recovered) =
        openlens_storage::Writer::open(&data_dir, openlens_storage::FlushPolicy::default())
            .map_err(|e| e.to_string())?;
    if recovered > 0 {
        tracing::info!(recovered, "recovered events from the write-ahead log");
    }
    let session_key = openlens_server::secrets::session_key(&data_dir)?;
    let session_gen = openlens_server::tokens::session_generation(&meta)?;
    let meta = Arc::new(meta);
    openlens_query::delete_spilled(&data_dir);
    // Identity is read from the metadata store, kept at ingestion (#450).
    let query = openlens_query::QueryEngine::new(&data_dir, openlens_query::Limits::from_host())
        .with_identity(openlens_server::identity::source(meta.clone()))
        .keeping_long();
    Ok(openlens_server::AppState {
        meta,
        writer: Arc::new(Mutex::new(writer)),
        query,
        data_dir,
        admin_token_hash: admin_token_hash.into(),
        session_key: session_key.into(),
        boards: Default::default(),
        flushing: Default::default(),
        metrics: Default::default(),
        disk_space: openlens_server::disk_space,
        session_gen: Arc::new(std::sync::atomic::AtomicU64::new(session_gen)),
        caches: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_chosen_admin_token_stops_the_start() {
        assert!(check_admin_token(Some("adm_test")).is_err());
        let err = check_admin_token(Some("adm_test"))
            .err()
            .unwrap_or_default();
        assert!(err.contains("OPENLENS_ADMIN_TOKEN"), "{err}");
        assert!(check_admin_token(Some(&"a".repeat(MIN_ADMIN_TOKEN))).is_ok());
        assert!(check_admin_token(None).is_ok(), "unset: generated");
        assert!(check_admin_token(Some("")).is_ok(), "empty: generated");
    }

    #[test]
    fn only_no_argument_starts_the_server() {
        assert_eq!(command(None), Command::Serve);
        assert_eq!(command(Some("backup")), Command::Backup);
        assert_eq!(command(Some("--version")), Command::Version);
        assert_eq!(command(Some("--help")), Command::Help);
        for typo in ["bakcup", "serve", "", "--versoin"] {
            assert_eq!(command(Some(typo)), Command::Unknown(typo));
        }
    }

    #[test]
    fn a_secret_that_ends_with_a_newline_is_the_one_people_type() {
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(given(some("a-long-token\n")), some("a-long-token"));
        assert_eq!(given(some(" key ")), some("key"));
        assert_eq!(given(some("\n")), None, "blank: not set");
        assert_eq!(given(None), None);
    }
}
