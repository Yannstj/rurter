use thiserror::Error;

use crate::{AuthError, Authenticator, Provider, StoreError, TokenStore, UserId};

#[derive(Debug, Error)]
pub enum LoginError {
    // `#[from]` permet à `?` de convertir l'erreur vers `LoginError`.
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("aucun jeton de rafraîchissement reçu : la session ne pourrait pas être conservée")]
    NoRefreshToken,
}

pub async fn login(
    authenticator: &impl Authenticator,
    store: &impl TokenStore,
    user: &UserId,
    provider: Provider,
) -> Result<(), LoginError> {
    let token = authenticator.authorize().await?;
    if token.refresh_token.is_none() {
        return Err(LoginError::NoRefreshToken);
    }
    store.save(user, provider, &token)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::Token;

    struct FakeAuthenticator {
        refresh_token: Option<String>,
    }

    impl Authenticator for FakeAuthenticator {
        async fn authorize(&self) -> Result<Token, AuthError> {
            Ok(Token {
                access_token: "access".into(),
                refresh_token: self.refresh_token.clone(),
                expires_at: None,
            })
        }
    }

    // `RefCell` autorise à modifier à travers `&self`.
    #[derive(Default)]
    struct MemoryStore(RefCell<Option<Token>>);

    impl TokenStore for MemoryStore {
        fn save(&self, _: &UserId, _: Provider, token: &Token) -> Result<(), StoreError> {
            self.0.replace(Some(token.clone()));
            Ok(())
        }

        fn load(&self, _: &UserId, _: Provider) -> Result<Option<Token>, StoreError> {
            Ok(self.0.borrow().clone())
        }
    }

    async fn run(refresh_token: Option<&str>) -> (Result<(), LoginError>, MemoryStore) {
        let authenticator = FakeAuthenticator {
            refresh_token: refresh_token.map(String::from),
        };
        let store = MemoryStore::default();
        let result = login(&authenticator, &store, &UserId::local(), Provider::Outlook).await;
        (result, store)
    }

    #[tokio::test]
    async fn saves_the_token() {
        let (result, store) = run(Some("refresh")).await;

        assert!(result.is_ok());
        assert!(store.0.borrow().is_some());
    }

    #[tokio::test]
    async fn refuses_a_session_that_cannot_be_refreshed() {
        let (result, store) = run(None).await;

        assert!(matches!(result, Err(LoginError::NoRefreshToken)));
        assert!(store.0.borrow().is_none());
    }
}
