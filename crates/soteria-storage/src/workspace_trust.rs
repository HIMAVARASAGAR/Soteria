//! Remember decisions only for the exact directory identity in user-controlled storage.
use super::{StorageDb, StorageError};
use rusqlite::{OptionalExtension, params};
use std::path::{Path, PathBuf};

impl StorageDb {
    #[cfg(unix)]
    fn workspace_identity(&self, cwd: &Path) -> Result<Option<(PathBuf, String)>, StorageError> {
        use std::os::unix::fs::MetadataExt;
        let cwd = cwd.canonicalize()?;
        let config = self.config_dir.canonicalize()?;
        if config.starts_with(&cwd) || dirs::home_dir().is_some_and(|home| home == cwd) {
            return Ok(None);
        }
        let uid = rustix::process::geteuid().as_raw();
        for (path, is_dir) in [(config.clone(), true), (config.join("soteria.db"), false)] {
            let meta = std::fs::symlink_metadata(path)?;
            if meta.uid() != uid
                || meta.mode() & 0o022 != 0
                || (is_dir && !meta.is_dir())
                || (!is_dir && !meta.is_file())
            {
                return Ok(None);
            }
        }
        let meta = std::fs::metadata(&cwd)?;
        if !meta.is_dir() {
            return Ok(None);
        }
        let identity = format!(
            "{}:{}:{}:{}:{}",
            meta.dev(),
            meta.ino(),
            meta.uid(),
            meta.gid(),
            meta.mode()
        );
        Ok(Some((cwd, identity)))
    }

    #[cfg(not(unix))]
    fn workspace_identity(&self, _: &Path) -> Result<Option<(PathBuf, String)>, StorageError> {
        Ok(None)
    }

    pub fn workspace_decision(&self, cwd: &Path) -> Result<Option<bool>, StorageError> {
        let Some((path, identity)) = self.workspace_identity(cwd)? else {
            return Ok(None);
        };
        Ok(self
            .conn
            .lock()
            .expect("db mutex")
            .query_row(
                "SELECT trusted FROM workspace_decisions WHERE path = ?1 AND identity = ?2",
                params![path.as_os_str().as_encoded_bytes(), identity],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn remember_workspace(&self, cwd: &Path, trusted: bool) -> Result<bool, StorageError> {
        let Some((path, identity)) = self.workspace_identity(cwd)? else {
            return Ok(false);
        };
        self.conn.lock().expect("db mutex").execute(
            "INSERT INTO workspace_decisions (path, identity, trusted) VALUES (?1, ?2, ?3) ON CONFLICT(path) DO UPDATE SET identity=excluded.identity, trusted=excluded.trusted",
            params![path.as_os_str().as_encoded_bytes(), identity, trusted]
        )?;
        Ok(true)
    }

    pub fn forget_workspace(&self, cwd: &Path) -> Result<(), StorageError> {
        let path = cwd.canonicalize()?;
        self.conn.lock().expect("db mutex").execute(
            "DELETE FROM workspace_decisions WHERE path = ?1",
            [path.as_os_str().as_encoded_bytes()],
        )?;
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn trust_is_scoped_to_directory_identity_and_survives_restart() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let ws = root.join("workspace");
        let cfg = root.join("config");
        std::fs::create_dir_all(&ws).unwrap();
        let db = StorageDb::open_in_dir(&cfg).unwrap();
        assert_eq!(db.workspace_decision(&ws).unwrap(), None);
        assert!(db.remember_workspace(&ws, false).unwrap());
        drop(db);
        let db = StorageDb::open_in_dir(&cfg).unwrap();
        assert_eq!(db.workspace_decision(&ws).unwrap(), Some(false));
        assert!(db.remember_workspace(&ws, true).unwrap());
        assert_eq!(db.workspace_decision(&ws).unwrap(), Some(true));
        std::fs::rename(&ws, root.join("original")).unwrap();
        std::fs::create_dir(&ws).unwrap();
        assert_eq!(db.workspace_decision(&ws).unwrap(), None);
        db.remember_workspace(&ws, true).unwrap();
        db.forget_workspace(&ws).unwrap();
        assert_eq!(db.workspace_decision(&ws).unwrap(), None);
        assert!(!db.remember_workspace(&root, true).unwrap());
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
