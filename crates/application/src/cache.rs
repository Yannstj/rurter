use std::collections::HashMap;

use domain::Email;

use crate::StoreError;

/// Port : les mails déjà lus d'un compte, pour ne pas les redemander au fournisseur.
/// L'expéditeur et l'objet d'un mail ne changent jamais : les garder est sûr.
pub trait EmailCache: Send + Sync {
    /// Les mails gardés, rangés par identifiant.
    fn known(&self) -> Result<HashMap<String, Email>, StoreError>;

    fn remember(&self, email: &Email) -> Result<(), StoreError>;

    /// Oublie les mails dont l'identifiant n'est pas dans `ids`.
    fn keep_only(&self, ids: &[String]) -> Result<(), StoreError>;
}

pub struct NoCache;

impl EmailCache for NoCache {
    fn known(&self) -> Result<HashMap<String, Email>, StoreError> {
        Ok(HashMap::new())
    }

    fn remember(&self, _: &Email) -> Result<(), StoreError> {
        Ok(())
    }

    fn keep_only(&self, _: &[String]) -> Result<(), StoreError> {
        Ok(())
    }
}
