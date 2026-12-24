use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::SystemTime;

use application::{Provider, StoreError, Token, TokenStore, UserId};
use serde::{Deserialize, Serialize};

pub struct FileTokenStore {
    root: PathBuf,
}

/// Format du fichier, séparé de `Token` pour que le cœur ignore la sérialisation.
#[derive(Serialize, Deserialize)]
struct StoredToken {
    access_token: String,
    refresh_token: Option<String>,
    expires_at: Option<SystemTime>,
}

impl FileTokenStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path(&self, user: &UserId, provider: Provider) -> PathBuf {
        let name = match provider {
            Provider::Outlook => "outlook.json",
        };
        self.root.join("tokens").join(user.as_str()).join(name)
    }

    fn write(&self, path: PathBuf, content: &[u8]) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
        // Écriture à côté puis renommage : une coupure ne laisse pas un fichier à moitié écrit.
        let temporary = path.with_extension("tmp");
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temporary)?
            .write_all(content)?;
        fs::rename(temporary, path)
    }
}

impl TokenStore for FileTokenStore {
    fn save(&self, user: &UserId, provider: Provider, token: &Token) -> Result<(), StoreError> {
        let stored = StoredToken {
            access_token: token.access_token.clone(),
            refresh_token: token.refresh_token.clone(),
            expires_at: token.expires_at,
        };
        let content = serde_json::to_vec(&stored).map_err(store_error)?;
        self.write(self.path(user, provider), &content)
            .map_err(store_error)
    }

    fn load(&self, user: &UserId, provider: Provider) -> Result<Option<Token>, StoreError> {
        let content = match fs::read(self.path(user, provider)) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(store_error(error)),
        };
        let stored: StoredToken = serde_json::from_slice(&content).map_err(store_error)?;
        Ok(Some(Token {
            access_token: stored.access_token,
            refresh_token: stored.refresh_token,
            expires_at: stored.expires_at,
        }))
    }
}

fn store_error(error: impl ToString) -> StoreError {
    StoreError(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn saves_and_loads_a_token_readable_by_its_owner_only() {
        let directory = tempfile::tempdir().unwrap();
        let store = FileTokenStore::new(directory.path().to_owned());
        let user = UserId::local();
        let token = Token {
            access_token: "access".into(),
            refresh_token: Some("refresh".into()),
            expires_at: Some(SystemTime::UNIX_EPOCH),
        };

        assert!(store.load(&user, Provider::Outlook).unwrap().is_none());
        store.save(&user, Provider::Outlook, &token).unwrap();

        assert!(store.load(&user, Provider::Outlook).unwrap() == Some(token));
        let metadata = fs::metadata(store.path(&user, Provider::Outlook)).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    }
}
