use std::io::{self, Read, Write};
use std::path::Path;

use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub struct CacheAuthenticator {
    key: [u8; 32],
}

impl std::fmt::Debug for CacheAuthenticator {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CacheAuthenticator")
            .finish_non_exhaustive()
    }
}

impl CacheAuthenticator {
    pub fn open(directory: &cap_std::fs::Dir, path: &Path, rooted: bool) -> io::Result<Self> {
        crate::authority::current()
            .check(crate::authority::CommandEffect::CacheMutate, None)
            .map_err(|_| {
                io::Error::new(io::ErrorKind::PermissionDenied, "cache mutation refused")
            })?;
        let master = state_key(rooted)
            .or_else(|_| super::cache::load_or_mint_secret(directory, path, rooted))?;
        Self::derive(&master, path)
    }

    fn derive(master: &[u8; 32], path: &Path) -> io::Result<Self> {
        let canonical = std::fs::canonicalize(path)?;
        let mut mac = HmacSha256::new_from_slice(master).expect("valid HMAC key");
        mac.update(b"paredit-cache-directory-v1\0");
        mac.update(canonical.as_os_str().as_encoded_bytes());
        Ok(Self {
            key: mac.finalize().into_bytes().into(),
        })
    }

    #[must_use]
    pub fn sign(&self, name: &str, payload: &[u8]) -> String {
        use std::fmt::Write as _;
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("valid HMAC key");
        mac.update(&(name.len() as u64).to_le_bytes());
        mac.update(name.as_bytes());
        mac.update(payload);
        let mut result = String::with_capacity(64);
        for byte in mac.finalize().into_bytes() {
            write!(&mut result, "{byte:02x}").expect("write to string");
        }
        result
    }

    #[must_use]
    pub fn verify(&self, name: &str, payload: &[u8], tag: &str) -> bool {
        let actual = self.sign(name, payload);
        actual.len() == tag.len()
            && actual
                .bytes()
                .zip(tag.bytes())
                .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
                == 0
    }
}

#[cfg(unix)]
fn state_key(rooted: bool) -> io::Result<[u8; 32]> {
    use std::os::unix::fs::DirBuilderExt as _;
    let explicit = std::env::var_os("PAREDIT_STATE_DIR");
    let state = if let Some(path) = explicit.as_ref() {
        std::path::PathBuf::from(path)
    } else {
        if rooted {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "implicit state outside root",
            ));
        }
        let base = std::env::var_os("XDG_STATE_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|home| std::path::PathBuf::from(home).join(".local/state"))
            })
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "state directory unavailable")
            })?;
        let state = base.join("paredit");
        match std::fs::DirBuilder::new().mode(0o700).create(&state) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        state
    };
    state_key_at(&state)
}

#[cfg(unix)]
fn state_key_at(state: &Path) -> io::Result<[u8; 32]> {
    use std::os::unix::fs::MetadataExt as _;
    let parent = state.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "state directory has no parent")
    })?;
    let name = state.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "state directory has no name")
    })?;
    let parent = cap_std::fs::Dir::open_ambient_dir(parent, cap_std::ambient_authority())?;
    let directory = crate::authority::strict_directory(&parent, Path::new(name), false)?;
    let metadata = directory.try_clone()?.into_std_file().metadata()?;
    if !metadata.is_dir()
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.mode() & 0o7777 != 0o700
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe state directory",
        ));
    }
    let name = Path::new("cache-master-key");
    let read = || -> io::Result<[u8; 32]> {
        let file = crate::authority::strict_open(&directory, name)?.into_std();
        let metadata = file.metadata()?;
        if metadata.uid() != rustix::process::geteuid().as_raw()
            || metadata.mode() & 0o7777 != 0o600
            || metadata.len() != 32
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unsafe state key",
            ));
        }
        let mut bytes = [0; 32];
        (&file).read_exact(&mut bytes)?;
        Ok(bytes)
    };
    match read() {
        Ok(key) => return Ok(key),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut bytes = [0; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let mut options = cap_std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    use cap_std::fs::OpenOptionsExt as _;
    options.mode(0o600);
    match directory.open_with(name, &options) {
        Ok(mut file) => {
            file.write_all(&bytes)?;
            Ok(bytes)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => read(),
        Err(error) => Err(error),
    }
}

#[cfg(not(unix))]
fn state_key(_rooted: bool) -> io::Result<[u8; 32]> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "state key unavailable",
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn state_key_requires_private_owned_directory_and_file() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let first = state_key_at(directory.path()).unwrap();
        assert_eq!(first, state_key_at(directory.path()).unwrap());
        let key = directory.path().join("cache-master-key");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(state_key_at(directory.path()).is_err());
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(state_key_at(directory.path()).is_err());
    }

    #[test]
    fn state_key_refuses_symlink_directory() {
        let parent = tempfile::tempdir().unwrap();
        let actual = parent.path().join("actual");
        std::fs::create_dir(&actual).unwrap();
        std::fs::set_permissions(&actual, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link = parent.path().join("link");
        std::os::unix::fs::symlink(&actual, &link).unwrap();
        assert!(state_key_at(&link).is_err());
    }

    #[test]
    fn cache_directories_derive_incompatible_authenticators() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let key = [42; 32];
        let a = CacheAuthenticator::derive(&key, first.path()).unwrap();
        let b = CacheAuthenticator::derive(&key, second.path()).unwrap();
        let tag = a.sign("entry", b"payload");
        assert!(a.verify("entry", b"payload", &tag));
        assert!(!b.verify("entry", b"payload", &tag));
    }
}
