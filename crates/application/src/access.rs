use std::time::{Duration, SystemTime};

use thiserror::Error;

use crate::{Account, AuthError, Authenticator, StoreError, Token, TokenStore, UserId};

/// Marge pour ne pas envoyer un jeton qui expirerait pendant la requête.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);

#[derive(Debug, Error)]
pub enum AccessError {
    #[error(
        "pas de session enregistrée : lance `rurter login` (avec `--account` pour un compte nommé)"
    )]
    NotLoggedIn,
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Un jeton d'accès utilisable, renouvelé et réenregistré s'il a expiré.
pub async fn access_token(
    authenticator: &impl Authenticator,
    store: &impl TokenStore,
    user: &UserId,
    account: &Account,
) -> Result<String, AccessError> {
    // `let ... else` : on sort tout de suite s'il n'y a rien.
    let Some(token) = store.load(user, account)? else {
        return Err(AccessError::NotLoggedIn);
    };
    if is_valid(&token) {
        return Ok(token.access_token);
    }

    let refresh_token = token.refresh_token.ok_or(AccessError::NotLoggedIn)?;
    let mut renewed = authenticator
        .refresh(&refresh_token)
        .await?
        .ok_or(AccessError::NotLoggedIn)?;
    // Le serveur ne renvoie pas toujours un nouveau jeton de rafraîchissement.
    renewed.refresh_token.get_or_insert(refresh_token);
    store.save(user, account, &renewed)?;
    Ok(renewed.access_token)
}

fn is_valid(token: &Token) -> bool {
    token
        .expires_at
        .is_some_and(|expiry| expiry > SystemTime::now() + EXPIRY_MARGIN)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::{AccountName, Provider};

    fn account() -> Account {
        Account::default_for(Provider::Outlook)
    }

    // `RefCell` autorise à modifier à travers `&self`.
    #[derive(Default)]
    pub(crate) struct MemoryStore(pub(crate) RefCell<Option<Token>>);

    impl TokenStore for MemoryStore {
        fn save(&self, _: &UserId, _: &Account, token: &Token) -> Result<(), StoreError> {
            self.0.replace(Some(token.clone()));
            Ok(())
        }

        fn load(&self, _: &UserId, _: &Account) -> Result<Option<Token>, StoreError> {
            Ok(self.0.borrow().clone())
        }

        fn provider_of(&self, _: &UserId, _: &AccountName) -> Result<Option<Provider>, StoreError> {
            unreachable!("le compte est déjà choisi")
        }
    }

    struct Refresher {
        session_alive: bool,
    }

    impl Authenticator for Refresher {
        async fn authorize(&self) -> Result<Token, AuthError> {
            unreachable!("aucune connexion attendue")
        }

        async fn refresh(&self, _: &str) -> Result<Option<Token>, AuthError> {
            Ok(self.session_alive.then(|| Token {
                access_token: "new".into(),
                refresh_token: None,
                expires_at: None,
            }))
        }
    }

    fn store_expiring_in(seconds: u64) -> MemoryStore {
        MemoryStore(RefCell::new(Some(Token {
            access_token: "old".into(),
            refresh_token: Some("refresh".into()),
            expires_at: Some(SystemTime::now() + Duration::from_secs(seconds)),
        })))
    }

    async fn access(store: &MemoryStore) -> Result<String, AccessError> {
        let refresher = Refresher {
            session_alive: true,
        };
        access_token(&refresher, store, &UserId::local(), &account()).await
    }

    #[tokio::test]
    async fn keeps_a_valid_token() {
        assert_eq!(access(&store_expiring_in(3600)).await.unwrap(), "old");
    }

    #[tokio::test]
    async fn renews_an_expiring_token_and_keeps_the_refresh_token() {
        let store = store_expiring_in(10);

        assert_eq!(access(&store).await.unwrap(), "new");
        let saved = store.0.borrow().clone().unwrap();
        assert!(saved.refresh_token.as_deref() == Some("refresh"));
    }

    #[tokio::test]
    async fn asks_to_log_in_when_the_session_has_expired() {
        let refresher = Refresher {
            session_alive: false,
        };
        let store = store_expiring_in(10);

        let result = access_token(&refresher, &store, &UserId::local(), &account()).await;

        assert!(matches!(result, Err(AccessError::NotLoggedIn)));
    }

    #[tokio::test]
    async fn asks_to_log_in_without_a_session() {
        let result = access(&MemoryStore::default()).await;

        assert!(matches!(result, Err(AccessError::NotLoggedIn)));
    }
}
