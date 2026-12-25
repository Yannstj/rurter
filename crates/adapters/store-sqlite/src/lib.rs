use std::fs::{DirBuilder, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use application::{Decision, DecisionStore, Source, StoreError, UserId};
use rusqlite::{Connection, Row, params};

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS decisions (
        id          INTEGER PRIMARY KEY,
        user_id     TEXT NOT NULL,
        email_id    TEXT NOT NULL,
        sender      TEXT NOT NULL,
        subject     TEXT NOT NULL,
        destination TEXT NOT NULL,
        source      TEXT NOT NULL,
        decided_at  INTEGER NOT NULL
    )";

pub struct SqliteDecisionStore {
    connection: Connection,
}

impl SqliteDecisionStore {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)
                .map_err(store_error)?;
        }
        // La base contient des objets de mails : créée lisible par son seul propriétaire.
        OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(path)
            .map_err(store_error)?;

        let connection = Connection::open(path).map_err(store_error)?;
        connection.execute(SCHEMA, []).map_err(store_error)?;
        Ok(Self { connection })
    }
}

impl DecisionStore for SqliteDecisionStore {
    fn record(&self, user: &UserId, decision: &Decision) -> Result<(), StoreError> {
        let source = match decision.source {
            Source::Rule => "rule",
        };
        let decided_at = decision
            .decided_at
            .duration_since(UNIX_EPOCH)
            .map_err(store_error)?
            .as_secs() as i64;

        // Les `?1`, `?2`… évitent qu'un objet de mail soit interprété comme du SQL.
        self.connection
            .execute(
                "INSERT INTO decisions
                 (user_id, email_id, sender, subject, destination, source, decided_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    user.as_str(),
                    decision.email_id,
                    decision.sender,
                    decision.subject,
                    decision.destination,
                    source,
                    decided_at
                ],
            )
            .map_err(store_error)?;
        Ok(())
    }

    fn history(&self, user: &UserId, limit: usize) -> Result<Vec<Decision>, StoreError> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT email_id, sender, subject, destination, source, decided_at
                 FROM decisions WHERE user_id = ?1 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(store_error)?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = statement
            .query_map(params![user.as_str(), limit], to_decision)
            .map_err(store_error)?;
        // Une liste de `Result` se rassemble en un seul `Result` : la première erreur l'emporte.
        rows.collect::<Result<_, _>>().map_err(store_error)
    }
}

fn to_decision(row: &Row) -> rusqlite::Result<Decision> {
    let source = match row.get::<_, String>(4)?.as_str() {
        "rule" => Source::Rule,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(Decision {
        email_id: row.get(0)?,
        sender: row.get(1)?,
        subject: row.get(2)?,
        destination: row.get(3)?,
        source,
        decided_at: SystemTime::UNIX_EPOCH
            + Duration::from_secs(row.get::<_, i64>(5)?.unsigned_abs()),
    })
}

fn store_error(error: impl ToString) -> StoreError {
    StoreError(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn decision(email_id: &str) -> Decision {
        Decision {
            email_id: email_id.into(),
            sender: "a@b.fr".into(),
            subject: "L'objet; DROP TABLE decisions".into(),
            destination: "Voyage".into(),
            source: Source::Rule,
            decided_at: UNIX_EPOCH + Duration::from_secs(1_000),
        }
    }

    #[test]
    fn keeps_history_per_user_across_openings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("rurter.db");
        let user = UserId::local();
        let store = SqliteDecisionStore::open(&path).unwrap();
        store.record(&user, &decision("1")).unwrap();
        store.record(&user, &decision("2")).unwrap();
        store
            .record(&UserId::new("autre").unwrap(), &decision("3"))
            .unwrap();
        drop(store);

        let store = SqliteDecisionStore::open(&path).unwrap();

        assert_eq!(
            store.history(&user, 10).unwrap(),
            [decision("2"), decision("1")]
        );
        assert_eq!(store.history(&user, 1).unwrap().len(), 1);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
