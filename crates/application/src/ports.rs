use domain::Email;
use thiserror::Error;

use crate::{Account, AccountName, Decision, Provider, Token, UserId};

#[derive(Debug, Error)]
#[error("connexion refusée : {0}")]
pub struct AuthError(pub String);

#[derive(Debug, Error)]
#[error("accès aux données locales impossible : {0}")]
pub struct StoreError(pub String);

#[derive(Debug, Error)]
#[error("lecture des mails impossible : {0}")]
pub struct MailError(pub String);

pub trait MailProvider {
    /// Les mails de la boîte de réception, du plus récent au plus ancien.
    fn latest(&self, limit: usize) -> impl Future<Output = Result<Vec<Email>, MailError>> + Send;
}

pub struct Folder {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveOutcome {
    Moved,
    /// Le mail n'existe plus, par exemple supprimé définitivement.
    Gone,
}

pub enum Target<'a> {
    /// Retour dans la boîte de réception. `folder` : le dossier que le mail quitte, s'il existe
    /// encore (avec Gmail, il faut retirer son libellé).
    Inbox {
        folder: Option<&'a str>,
    },
    Junk,
    // `'a` : on prête l'identifiant, `Target` ne peut pas vivre plus longtemps que lui.
    Folder(&'a str),
}

pub trait MailOrganizer {
    fn folders(&self) -> impl Future<Output = Result<Vec<Folder>, MailError>> + Send;

    fn create_folder(&self, name: &str) -> impl Future<Output = Result<Folder, MailError>> + Send;

    fn move_email(
        &self,
        email_id: &str,
        target: Target<'_>,
    ) -> impl Future<Output = Result<MoveOutcome, MailError>> + Send;
}

pub trait Authenticator {
    // Équivaut à `async fn`, en exigeant en plus que le résultat puisse changer de thread (`Send`).
    fn authorize(&self) -> impl Future<Output = Result<Token, AuthError>> + Send;

    /// `None` : la session n'est plus valable, il faut se reconnecter.
    fn refresh(
        &self,
        refresh_token: &str,
    ) -> impl Future<Output = Result<Option<Token>, AuthError>> + Send;
}

pub trait TokenStore {
    fn save(&self, user: &UserId, account: &Account, token: &Token) -> Result<(), StoreError>;

    fn load(&self, user: &UserId, account: &Account) -> Result<Option<Token>, StoreError>;

    /// Le fournisseur d'un compte déjà connecté, `None` s'il est inconnu.
    fn provider_of(
        &self,
        user: &UserId,
        name: &AccountName,
    ) -> Result<Option<Provider>, StoreError>;
}

pub trait DecisionStore {
    fn record(&self, user: &UserId, decision: &Decision) -> Result<(), StoreError>;

    /// Les dernières décisions, de la plus récente à la plus ancienne.
    fn history(
        &self,
        user: &UserId,
        account: &Account,
        limit: usize,
    ) -> Result<Vec<Decision>, StoreError>;

    /// Les déplacements pas encore annulés du tri le plus récent.
    fn last_run(&self, user: &UserId, account: &Account) -> Result<Vec<Decision>, StoreError>;

    fn mark_undone(&self, user: &UserId, decision: &Decision) -> Result<(), StoreError>;
}
