//! Profile metadata and active bindings. Credentials never enter SQLite.
use super::{StorageDb, StorageError};
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderProfile {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub endpoint: String,
    pub model: String,
    /// "environment", "none", or an opaque platform credential record ID.
    pub credential: String,
}

fn decode(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProviderProfile> {
    Ok(ProviderProfile {
        id: row.get(0)?,
        name: row.get(1)?,
        provider: row.get(2)?,
        endpoint: row.get(3)?,
        model: row.get(4)?,
        credential: row.get(5)?,
    })
}

impl StorageDb {
    pub fn profiles(&self) -> Result<Vec<ProviderProfile>, StorageError> {
        let conn = self.conn.lock().expect("db mutex");
        let mut query=conn.prepare("SELECT id,name,provider,endpoint,model,credential FROM provider_profiles ORDER BY name COLLATE NOCASE,id")?;
        Ok(query.query_map([], decode)?.collect::<Result<_, _>>()?)
    }

    /// The presence of an empty assignment records a deliberate disconnect.
    pub fn profile_assignment(
        &self,
        session: &str,
    ) -> Result<Option<Option<String>>, StorageError> {
        Ok(self.conn.lock().expect("db mutex").query_row(
            "SELECT profile FROM provider_assignments WHERE scope IN ('',?1) ORDER BY (scope=?1) DESC LIMIT 1",[session],|row|row.get(0)).optional()?)
    }

    pub fn activate_profile(
        &self,
        session: &str,
        id: &str,
        save: Option<&ProviderProfile>,
        route_key: &str,
        model: &str,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().expect("db mutex");
        let tx = conn.transaction()?;
        if let Some(p) = save {
            tx.execute("INSERT INTO provider_profiles(id,name,provider,endpoint,model,credential) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET name=excluded.name,provider=excluded.provider,endpoint=excluded.endpoint,model=excluded.model,credential=excluded.credential",
                params![p.id,p.name,p.provider,p.endpoint,p.model,p.credential])?;
        }
        tx.execute("INSERT INTO provider_assignments(scope,profile) VALUES('',?2),( ?1,?2) ON CONFLICT(scope) DO UPDATE SET profile=excluded.profile",params![session,id])?;
        let sql = "INSERT INTO model_preferences(route,session_id,model) VALUES(?1,?2,?3) ON CONFLICT(route,session_id) DO UPDATE SET model=excluded.model";
        if save.is_some() {
            tx.execute(sql, params![route_key, "", model])?;
        }
        tx.execute(sql, params![route_key, session, model])?;
        tx.execute("UPDATE sessions SET provider=(SELECT provider FROM provider_profiles WHERE id=?2),model=?3 WHERE id=?1",params![session,id,model])?;
        tx.commit()?;
        Ok(())
    }

    pub fn retired_credentials(&self) -> Result<Vec<ProviderProfile>, StorageError> {
        let conn = self.conn.lock().expect("db mutex");
        let mut query = conn.prepare(
            "SELECT id,name,provider,endpoint,model,credential FROM retired_credentials",
        )?;
        Ok(query.query_map([], decode)?.collect::<Result<_, _>>()?)
    }

    pub fn forget_retired_credential(&self, credential: &str) -> Result<(), StorageError> {
        self.conn.lock().expect("db mutex").execute(
            "DELETE FROM retired_credentials WHERE credential=?1",
            [credential],
        )?;
        Ok(())
    }

    pub fn inherit_profile(&self, session: &str, source: &str) -> Result<(), StorageError> {
        self.conn.lock().expect("db mutex").execute("INSERT OR IGNORE INTO provider_assignments(scope,profile) SELECT ?1,profile FROM provider_assignments WHERE scope IN ('',?2) ORDER BY (scope=?2) DESC LIMIT 1",params![session,source])?;
        Ok(())
    }

    pub fn remove_profile(&self, id: &str) -> Result<bool, StorageError> {
        Ok(self
            .conn
            .lock()
            .expect("db mutex")
            .execute("DELETE FROM provider_profiles WHERE id=?1", [id])?
            != 0)
    }
}
