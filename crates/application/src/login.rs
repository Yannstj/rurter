use thiserror::Error;

use crate::{Account, AuthError, Authenticator, StoreError, TokenStore, UserId};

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
    account: &Account,
) -> Result<(), LoginError> {
    let token = authenticator.authorize().await?;
    if token.refresh_token.is_none() {
        return Err(LoginError::NoRefreshToken);
    }
    store.save(user, account, &token)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::tests::MemoryStore;
    use crate::{Provider, Token};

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

        async fn refresh(&self, _: &str) -> Result<Option<Token>, AuthError> {
            unreachable!("la connexion ne rafraîchit rien")
        }
    }

    async fn run(refresh_token: Option<&str>) -> (Result<(), LoginError>, MemoryStore) {
        let authenticator = FakeAuthenticator {
            refresh_token: refresh_token.map(String::from),
        };
        let store = MemoryStore::default();
        let result = login(
            &authenticator,
            &store,
            &UserId::local(),
            &Account::default_for(Provider::Outlook),
        )
        .await;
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
