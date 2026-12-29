//! Secrets stored in the metadata store (#218: the S3 secret key), sealed
//! with ChaCha20-Poly1305. The key is `OPENLENS_SECRET_KEY` (64 hex
//! characters) when set, else `<data>/.secret.key`, made on first use
//! (mode 0600). Backups copy neither, so a restored store asks for its S3
//! secret again instead of carrying it to wherever the backup goes.

use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use ring::aead::{CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};

const FILE: &str = ".secret.key";
const SESSION_FILE: &str = ".session.key";
const OWNER_LINK_FILE: &str = "owner-link.txt";

fn key(data_dir: &Path) -> Result<LessSafeKey, String> {
    let bytes = match std::env::var("OPENLENS_SECRET_KEY")
        .ok()
        .filter(|v| !v.trim().is_empty())
    {
        Some(hexkey) => {
            hex::decode(hexkey.trim()).map_err(|_| "OPENLENS_SECRET_KEY must be hex")?
        }
        None => key_file(&data_dir.join(FILE))?,
    };
    if bytes.len() != 32 {
        return Err("the secret key must be 32 bytes (64 hex characters)".into());
    }
    let k = UnboundKey::new(&CHACHA20_POLY1305, &bytes).map_err(|_| "bad key")?;
    Ok(LessSafeKey::new(k))
}

/// The key in the file `path`, made when there is no such file. Any other
/// failure is returned: a key that cannot be read now is still the key, and
/// a new one in its place would lose all that it sealed.
fn key_file(path: &Path) -> Result<Vec<u8>, String> {
    static MAKING: Mutex<()> = Mutex::new(());
    if let Some(b) = read_key(path)? {
        return Ok(b);
    }
    // One at a time: the key of the first is the key of all.
    let _one = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(b) = read_key(path)? {
        return Ok(b);
    }
    if std::fs::symlink_metadata(path).is_ok() {
        return Err(format!("{}: a link to no file", path.display()));
    }
    new_key(path)
}

/// The content of a key file, `None` when there is none.
fn read_key(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write a new random key to `path`: whole on the disk, then renamed.
fn new_key(path: &Path) -> Result<Vec<u8>, String> {
    let mut b = vec![0u8; 32];
    SystemRandom::new()
        .fill(&mut b)
        .map_err(|_| "no randomness")?;
    let tmp = path.with_extension("tmp");
    let write = || -> std::io::Result<()> {
        let mut f = private_file(&tmp)?;
        f.write_all(&b)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(b)
}

/// A new file at `path` that only the server's user can read (mode 0600).
/// A file already there is replaced, never written through.
pub(crate) fn private_file(path: &Path) -> std::io::Result<File> {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// The key that signs session cookies and the OIDC flow:
/// `<data>/.session.key`, made on first use (mode 0600). It is not the
/// admin token, so a copy of the store or a log line with the token cannot
/// forge a session, and backups (which copy only `meta.db` and the data
/// trees) do not carry it. A new key signs everyone out.
pub fn session_key(data_dir: &Path) -> Result<String, String> {
    let path = data_dir.join(SESSION_FILE);
    let mut b = key_file(&path)?;
    // A file cut short never signed anything.
    if b.len() != 32 {
        b = new_key(&path)?;
    }
    Ok(hex::encode(b))
}

/// Write the first start's owner link to `<data>/owner-link.txt`, readable
/// by the server's user only (mode 0600), and return the file's path
/// (GHSA-cw55-f4wj-33cv, D-144). The link is full admin for an hour, so it
/// never goes to the log, which is often shipped elsewhere. A file left by
/// an earlier start is replaced, never written through.
pub fn write_owner_link(data_dir: &Path, link: &str) -> Result<PathBuf, String> {
    let path = owner_link_path(data_dir);
    let mut file = private_file(&path).map_err(|e| e.to_string())?;
    file.write_all(format!("{link}\n").as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// Where [`write_owner_link`] writes. The file goes once an owner link is
/// used.
pub fn owner_link_path(data_dir: &Path) -> PathBuf {
    data_dir.join(OWNER_LINK_FILE)
}

/// Seal `plain`: `hex(nonce || ciphertext || tag)`.
pub(crate) fn seal(data_dir: &Path, plain: &str) -> Result<String, String> {
    let k = key(data_dir)?;
    let mut nonce = [0u8; NONCE_LEN];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| "no randomness")?;
    let mut buf = plain.as_bytes().to_vec();
    k.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        ring::aead::Aad::empty(),
        &mut buf,
    )
    .map_err(|_| "seal failed")?;
    let mut out = nonce.to_vec();
    out.extend(buf);
    Ok(hex::encode(out))
}

/// Open a value made by [`seal`]. Fails when the key changed.
pub(crate) fn open(data_dir: &Path, sealed: &str) -> Result<String, String> {
    let k = key(data_dir)?;
    let raw = hex::decode(sealed).map_err(|_| "not a sealed value")?;
    if raw.len() < NONCE_LEN + 16 {
        return Err("not a sealed value".into());
    }
    let (n, rest) = raw.split_at(NONCE_LEN);
    let nonce = Nonce::try_assume_unique_for_key(n).map_err(|_| "bad nonce")?;
    let mut buf = rest.to_vec();
    let plain = k
        .open_in_place(nonce, ring::aead::Aad::empty(), &mut buf)
        .map_err(|_| "the secret key changed: enter the secret again")?;
    String::from_utf8(plain.to_vec()).map_err(|_| "not text".into())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn seals_and_opens_and_a_new_key_cannot_open() {
        let d = tempfile::tempdir().unwrap();
        let s = super::seal(d.path(), "s3cr3t").unwrap();
        assert!(!s.contains("s3cr3t"));
        assert_eq!(super::open(d.path(), &s).unwrap(), "s3cr3t");
        assert_ne!(super::seal(d.path(), "s3cr3t").unwrap(), s, "fresh nonce");
        let other = tempfile::tempdir().unwrap();
        assert!(super::open(other.path(), &s).is_err());
        assert!(super::open(d.path(), "zz").is_err());
    }

    /// A key file that is there but cannot be read (here a link to itself,
    /// which fails for every user) is an error, and is left as it is.
    #[cfg(unix)]
    #[test]
    fn a_key_that_cannot_be_read_is_never_replaced() {
        let d = tempfile::tempdir().unwrap();
        for name in [super::FILE, super::SESSION_FILE] {
            std::os::unix::fs::symlink(name, d.path().join(name)).unwrap();
        }
        assert!(super::seal(d.path(), "s3cr3t").is_err());
        assert!(super::session_key(d.path()).is_err());
        // Nor is a link whose file is away for now.
        let away = tempfile::tempdir().unwrap();
        for name in [super::FILE, super::SESSION_FILE] {
            std::os::unix::fs::symlink("not-there", away.path().join(name)).unwrap();
        }
        assert!(super::seal(away.path(), "s3cr3t").is_err());
        assert!(super::session_key(away.path()).is_err());
        for dir in [&d, &away] {
            for name in [super::FILE, super::SESSION_FILE] {
                let kept = std::fs::symlink_metadata(dir.path().join(name)).unwrap();
                assert!(kept.file_type().is_symlink(), "{name}");
            }
        }
    }

    #[test]
    fn the_first_secrets_sealed_at_once_share_one_key() {
        let d = tempfile::tempdir().unwrap();
        let sealed: Vec<String> = std::thread::scope(|s| {
            let all: Vec<_> = (0..8)
                .map(|_| s.spawn(|| super::seal(d.path(), "s3cr3t").unwrap()))
                .collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        for one in sealed {
            assert_eq!(super::open(d.path(), &one).unwrap(), "s3cr3t");
        }
    }

    #[test]
    fn the_session_key_stays_the_same() {
        let d = tempfile::tempdir().unwrap();
        let first = super::session_key(d.path()).unwrap();
        assert_eq!(super::session_key(d.path()).unwrap(), first);
    }
}
