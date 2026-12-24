use thiserror::Error;

use crate::{Provider, Token, UserId};

#[derive(Debug, Error)]
#[error("connexion refusée : {0}")]
pub struct AuthError(pub String);

#[derive(Debug, Error)]
#[error("accès aux jetons impossible : {0}")]
pub struct StoreError(pub String);

pub trait Authenticator {
    // Équivaut à `async fn`, en exigeant en plus que le résultat puisse changer de thread (`Send`).
    fn authorize(&self) -> impl Future<Output = Result<Token, AuthError>> + Send;
}

pub trait TokenStore {
    fn save(&self, user: &UserId, provider: Provider, token: &Token) -> Result<(), StoreError>;

    fn load(&self, user: &UserId, provider: Provider) -> Result<Option<Token>, StoreError>;
}
