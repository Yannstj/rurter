use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::SystemTime;

use application::{Account, AccountName, Provider, StoreError, Token, TokenStore, UserId};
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
    /// Absent des fichiers écrits avant les comptes nommés.
    #[serde(default)]
    provider: Option<String>,
}

impl FileTokenStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn path(&self, user: &UserId, account: &str) -> PathBuf {
        let name = format!("{account}.json");
        self.root.join("tokens").join(user.as_str()).join(name)
    }

    fn read(&self, user: &UserId, account: &str) -> Result<Option<StoredToken>, StoreError> {
        let content = match fs::read(self.path(user, account)) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(store_error(error)),
        };
        serde_json::from_slice(&content)
            .map(Some)
            .map_err(store_error)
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
    fn save(&self, user: &UserId, account: &Account, token: &Token) -> Result<(), StoreError> {
        let stored = StoredToken {
            access_token: token.access_token.clone(),
            refresh_token: token.refresh_token.clone(),
            expires_at: token.expires_at,
            provider: Some(account.provider().name().to_owned()),
        };
        let content = serde_json::to_vec(&stored).map_err(store_error)?;
        self.write(self.path(user, account.name()), &content)
            .map_err(store_error)
    }

    fn load(&self, user: &UserId, account: &Account) -> Result<Option<Token>, StoreError> {
        Ok(self.read(user, account.name())?.map(|stored| Token {
            access_token: stored.access_token,
            refresh_token: stored.refresh_token,
            expires_at: stored.expires_at,
        }))
    }

    fn provider_of(
        &self,
        user: &UserId,
        name: &AccountName,
    ) -> Result<Option<Provider>, StoreError> {
        Ok(self.read(user, name.as_str())?.and_then(|stored| {
            // Les anciens fichiers portent le nom de leur fournisseur.
            let provider = stored.provider.as_deref().unwrap_or(name.as_str());
            Provider::from_name(provider)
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
        let account = Account::default_for(Provider::Outlook);
        let token = Token {
            access_token: "access".into(),
            refresh_token: Some("refresh".into()),
            expires_at: Some(SystemTime::UNIX_EPOCH),
        };

        assert!(store.load(&user, &account).unwrap().is_none());
        store.save(&user, &account, &token).unwrap();

        assert!(store.load(&user, &account).unwrap() == Some(token));
        let metadata = fs::metadata(store.path(&user, account.name())).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn remembers_the_provider_of_each_account() {
        let directory = tempfile::tempdir().unwrap();
        let store = FileTokenStore::new(directory.path().to_owned());
        let user = UserId::local();
        let name = AccountName::new("veille").unwrap();
        let account = Account::new(name.clone(), Provider::Gmail).unwrap();
        let token = Token {
            access_token: "access".into(),
            refresh_token: None,
            expires_at: None,
        };

        assert_eq!(store.provider_of(&user, &name).unwrap(), None);
        store.save(&user, &account, &token).unwrap();

        assert_eq!(
            store.provider_of(&user, &name).unwrap(),
            Some(Provider::Gmail)
        );
    }

    #[test]
    fn reads_accounts_saved_before_they_had_names() {
        let directory = tempfile::tempdir().unwrap();
        let store = FileTokenStore::new(directory.path().to_owned());
        let user = UserId::local();
        let old = br#"{"access_token":"a","refresh_token":null,"expires_at":null}"#;
        store.write(store.path(&user, "gmail"), old).unwrap();

        let name = AccountName::new("gmail").unwrap();

        assert_eq!(
            store.provider_of(&user, &name).unwrap(),
            Some(Provider::Gmail)
        );
    }
}
