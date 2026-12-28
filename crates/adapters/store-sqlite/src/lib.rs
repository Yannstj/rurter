use std::collections::{HashMap, HashSet};
use std::fs::{DirBuilder, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use application::{Account, Decision, DecisionStore, EmailCache, Source, StoreError, UserId};
use domain::Email;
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
        decided_at  INTEGER NOT NULL,
        run_id      INTEGER NOT NULL DEFAULT 0,
        undone      INTEGER NOT NULL DEFAULT 0,
        -- Nom du compte.
        mailbox     TEXT NOT NULL DEFAULT 'outlook'
    )";

/// Les mails déjà lus, voir `EmailCache`.
const EMAILS_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS emails (
        user_id     TEXT NOT NULL,
        account     TEXT NOT NULL,
        email_id    TEXT NOT NULL,
        sender      TEXT NOT NULL,
        sender_name TEXT NOT NULL,
        subject     TEXT NOT NULL,
        PRIMARY KEY (user_id, account, email_id)
    )";

/// Colonnes ajoutées après la première version, pour mettre à niveau les bases existantes.
const ADDED_COLUMNS: [(&str, &str); 3] = [
    ("run_id", "INTEGER NOT NULL DEFAULT 0"),
    ("undone", "INTEGER NOT NULL DEFAULT 0"),
    ("mailbox", "TEXT NOT NULL DEFAULT 'outlook'"),
];

const COLUMNS: &str =
    "email_id, sender, subject, destination, source, decided_at, run_id, undone, mailbox";

pub struct SqliteDecisionStore {
    connection: Connection,
}

impl SqliteDecisionStore {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Ok(Self {
            connection: connect(path)?,
        })
    }

    /// `filter` est toujours un texte écrit ici, jamais une donnée extérieure.
    fn select(
        &self,
        filter: &str,
        parameters: impl rusqlite::Params,
    ) -> Result<Vec<Decision>, StoreError> {
        let mut statement = self
            .connection
            .prepare(&format!("SELECT {COLUMNS} FROM decisions {filter}"))
            .map_err(store_error)?;
        let rows = statement
            .query_map(parameters, to_decision)
            .map_err(store_error)?;
        // Une liste de `Result` se rassemble en un seul `Result` : la première erreur l'emporte.
        rows.collect::<Result<_, _>>().map_err(store_error)
    }
}

fn connect(path: &Path) -> Result<Connection, StoreError> {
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
    migrate(&connection).map_err(store_error)?;
    connection.execute(EMAILS_SCHEMA, []).map_err(store_error)?;
    Ok(connection)
}

fn migrate(connection: &Connection) -> rusqlite::Result<()> {
    for (name, definition) in ADDED_COLUMNS {
        let present = connection
            .prepare("SELECT 1 FROM pragma_table_info('decisions') WHERE name = ?1")?
            .exists([name])?;
        if !present {
            let statement = format!("ALTER TABLE decisions ADD COLUMN {name} {definition}");
            connection.execute(&statement, [])?;
        }
    }
    Ok(())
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
                 (user_id, email_id, sender, subject, destination, source, decided_at, run_id, mailbox)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    user.as_str(),
                    decision.email_id,
                    decision.sender,
                    decision.subject,
                    decision.destination,
                    source,
                    decided_at,
                    decision.run_id,
                    decision.account
                ],
            )
            .map_err(store_error)?;
        Ok(())
    }

    fn history(
        &self,
        user: &UserId,
        account: &Account,
        limit: usize,
    ) -> Result<Vec<Decision>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        self.select(
            "WHERE user_id = ?1 AND mailbox = ?2 ORDER BY id DESC LIMIT ?3",
            params![user.as_str(), account.name(), limit],
        )
    }

    fn last_run(&self, user: &UserId, account: &Account) -> Result<Vec<Decision>, StoreError> {
        self.select(
            "WHERE user_id = ?1 AND mailbox = ?2 AND undone = 0 AND run_id =
                 (SELECT MAX(run_id) FROM decisions
                  WHERE user_id = ?1 AND mailbox = ?2 AND undone = 0)
             ORDER BY id DESC",
            params![user.as_str(), account.name()],
        )
    }

    fn mark_undone(&self, user: &UserId, decision: &Decision) -> Result<(), StoreError> {
        self.connection
            .execute(
                "UPDATE decisions SET undone = 1
                 WHERE user_id = ?1 AND run_id = ?2 AND email_id = ?3 AND mailbox = ?4",
                params![
                    user.as_str(),
                    decision.run_id,
                    decision.email_id,
                    decision.account
                ],
            )
            .map_err(store_error)?;
        Ok(())
    }
}

pub struct SqliteEmailCache {
    // `Mutex` : la connexion SQLite ne se partage pas entre threads sans lui.
    connection: Mutex<Connection>,
    user: String,
    account: String,
}

impl SqliteEmailCache {
    pub fn open(path: &Path, user: &UserId, account: &Account) -> Result<Self, StoreError> {
        Ok(Self {
            connection: Mutex::new(connect(path)?),
            user: user.as_str().to_owned(),
            account: account.name().to_owned(),
        })
    }

    /// Efface tous les mails gardés pour ce compte, et dit combien.
    pub fn clear(&self) -> Result<usize, StoreError> {
        self.lock()?
            .execute(
                "DELETE FROM emails WHERE user_id = ?1 AND account = ?2",
                params![self.user, self.account],
            )
            .map_err(store_error)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.connection.lock().map_err(store_error)
    }
}

impl EmailCache for SqliteEmailCache {
    fn known(&self) -> Result<HashMap<String, Email>, StoreError> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare(
                "SELECT email_id, sender, sender_name, subject FROM emails
                 WHERE user_id = ?1 AND account = ?2",
            )
            .map_err(store_error)?;
        let rows = statement
            .query_map(params![self.user, self.account], |row| {
                let email = Email {
                    id: row.get(0)?,
                    sender: row.get(1)?,
                    sender_name: row.get(2)?,
                    subject: row.get(3)?,
                };
                Ok((email.id.clone(), email))
            })
            .map_err(store_error)?;
        rows.collect::<Result<_, _>>().map_err(store_error)
    }

    fn remember(&self, email: &Email) -> Result<(), StoreError> {
        self.lock()?
            .execute(
                "INSERT OR REPLACE INTO emails
                 (user_id, account, email_id, sender, sender_name, subject)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    self.user,
                    self.account,
                    email.id,
                    email.sender,
                    email.sender_name,
                    email.subject
                ],
            )
            .map_err(store_error)?;
        Ok(())
    }

    fn keep_only(&self, ids: &[String]) -> Result<(), StoreError> {
        let kept: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let gone: Vec<String> = self
            .known()?
            .into_keys()
            .filter(|id| !kept.contains(id.as_str()))
            .collect();

        let mut connection = self.lock()?;
        // Une transaction : une seule écriture sur le disque pour toutes les lignes.
        let transaction = connection.transaction().map_err(store_error)?;
        for id in gone {
            transaction
                .execute(
                    "DELETE FROM emails WHERE user_id = ?1 AND account = ?2 AND email_id = ?3",
                    params![self.user, self.account, id],
                )
                .map_err(store_error)?;
        }
        transaction.commit().map_err(store_error)
    }
}

fn to_decision(row: &Row) -> rusqlite::Result<Decision> {
    let source = match row.get::<_, String>(4)?.as_str() {
        "rule" => Source::Rule,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(Decision {
        account: row.get(8)?,
        run_id: row.get(6)?,
        undone: row.get(7)?,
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

    use application::{AccountName, Provider};

    use super::*;

    fn outlook() -> Account {
        Account::default_for(Provider::Outlook)
    }

    fn decision(email_id: &str) -> Decision {
        Decision {
            account: "outlook".into(),
            run_id: 1,
            undone: false,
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
            store.history(&user, &outlook(), 10).unwrap(),
            [decision("2"), decision("1")]
        );
        assert_eq!(store.history(&user, &outlook(), 1).unwrap().len(), 1);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn caches_emails_per_account() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("rurter.db");
        let user = UserId::local();
        let cache = SqliteEmailCache::open(&path, &user, &outlook()).unwrap();
        let gmail = Account::default_for(Provider::Gmail);
        let other = SqliteEmailCache::open(&path, &user, &gmail).unwrap();
        let email = |id: &str| Email {
            id: id.into(),
            sender: "a@b.fr".into(),
            sender_name: "A".into(),
            subject: "Objet".into(),
        };
        cache.remember(&email("1")).unwrap();
        cache.remember(&email("2")).unwrap();
        other.remember(&email("1")).unwrap();

        cache.keep_only(&["2".to_owned()]).unwrap();

        let known = cache.known().unwrap();
        assert_eq!(known.len(), 1);
        assert_eq!(known["2"].sender_name, "A");
        assert_eq!(other.clear().unwrap(), 1);
        assert_eq!(cache.known().unwrap().len(), 1);
    }

    #[test]
    fn undoes_one_run_at_a_time() {
        let directory = tempfile::tempdir().unwrap();
        let store = SqliteDecisionStore::open(&directory.path().join("rurter.db")).unwrap();
        let user = UserId::local();
        let older = decision("1");
        let newer = Decision {
            run_id: 2,
            ..decision("2")
        };
        store.record(&user, &older).unwrap();
        store.record(&user, &newer).unwrap();

        assert_eq!(
            store.last_run(&user, &outlook()).unwrap(),
            std::slice::from_ref(&newer)
        );
        store.mark_undone(&user, &newer).unwrap();

        assert_eq!(store.last_run(&user, &outlook()).unwrap(), [older]);
        assert!(store.history(&user, &outlook(), 1).unwrap()[0].undone);
    }

    #[test]
    fn upgrades_an_existing_database() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("rurter.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE decisions (id INTEGER PRIMARY KEY, user_id TEXT NOT NULL,
                     email_id TEXT NOT NULL, sender TEXT NOT NULL, subject TEXT NOT NULL,
                     destination TEXT NOT NULL, source TEXT NOT NULL, decided_at INTEGER NOT NULL);
                 INSERT INTO decisions VALUES (1, 'local', '1', 'a@b.fr', 's', 'Voyage', 'rule', 0);",
            )
            .unwrap();

        let store = SqliteDecisionStore::open(&path).unwrap();

        assert_eq!(
            store.last_run(&UserId::local(), &outlook()).unwrap().len(),
            1
        );
    }

    #[test]
    fn keeps_accounts_of_the_same_provider_apart() {
        let directory = tempfile::tempdir().unwrap();
        let store = SqliteDecisionStore::open(&directory.path().join("rurter.db")).unwrap();
        let user = UserId::local();
        let name = AccountName::new("veille").unwrap();
        let watch = Account::new(name, Provider::Gmail).unwrap();
        let personal = Decision {
            account: "gmail".into(),
            ..decision("1")
        };
        let newsletter = Decision {
            account: "veille".into(),
            run_id: 2,
            ..decision("2")
        };
        store.record(&user, &personal).unwrap();
        store.record(&user, &newsletter).unwrap();

        let gmail = Account::default_for(Provider::Gmail);
        assert_eq!(store.last_run(&user, &gmail).unwrap(), [personal]);
        assert_eq!(store.history(&user, &watch, 10).unwrap(), [newsletter]);
    }
}
