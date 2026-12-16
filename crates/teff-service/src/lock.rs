use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use fs4::{FileExt, TryLockError};

use crate::error::ServiceError;
use crate::types::ContentToken;

/// Advisory exclusive lock associated with one document path.
///
/// The lock file lives outside the work tree in the OS temporary directory and
/// is keyed by the canonical document path, so atomic replacement of the
/// document inode does not invalidate the lock.
#[derive(Debug)]
pub struct DocumentLock {
    file: File,
    pub path: PathBuf,
}

impl DocumentLock {
    pub fn try_acquire(path: &Path) -> Result<Self, ServiceError> {
        let identity = std::fs::canonicalize(path)
            .map_err(|error| ServiceError::io("canonicalize", Some(path), error))?;
        let key = ContentToken::from_bytes(identity.to_string_lossy().as_bytes());
        let lock_path = std::env::temp_dir().join(format!("teff-service-{key}.lock"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|error| ServiceError::io("open lock", Some(&lock_path), error))?;
        match FileExt::try_lock(&file) {
            Ok(()) => Ok(Self {
                file,
                path: path.to_path_buf(),
            }),
            Err(TryLockError::WouldBlock) => Err(ServiceError::Locked {
                path: path.to_path_buf(),
            }),
            Err(TryLockError::Error(error)) => {
                Err(ServiceError::io("lock", Some(&lock_path), error))
            }
        }
    }
}

impl Drop for DocumentLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

pub fn read_bytes_locked(path: &Path, _lock: &DocumentLock) -> Result<Vec<u8>, ServiceError> {
    std::fs::read(path).map_err(|error| ServiceError::io("read", Some(path), error))
}
