use domain::Email;
use thiserror::Error;

use crate::{Provider, Token, UserId};

#[derive(Debug, Error)]
#[error("connexion refusée : {0}")]
pub struct AuthError(pub String);

#[derive(Debug, Error)]
#[error("accès aux jetons impossible : {0}")]
pub struct StoreError(pub String);

#[derive(Debug, Error)]
#[error("lecture des mails impossible : {0}")]
pub struct MailError(pub String);

pub trait MailProvider {
    /// Les mails de la boîte de réception, du plus récent au plus ancien.
    fn latest(&self, limit: usize) -> impl Future<Output = Result<Vec<Email>, MailError>> + Send;
}

pub trait Authenticator {
    // Équivaut à `async fn`, en exigeant en plus que le résultat puisse changer de thread (`Send`).
    fn authorize(&self) -> impl Future<Output = Result<Token, AuthError>> + Send;

    fn refresh(&self, refresh_token: &str)
    -> impl Future<Output = Result<Token, AuthError>> + Send;
}

pub trait TokenStore {
    fn save(&self, user: &UserId, provider: Provider, token: &Token) -> Result<(), StoreError>;

    fn load(&self, user: &UserId, provider: Provider) -> Result<Option<Token>, StoreError>;
}
