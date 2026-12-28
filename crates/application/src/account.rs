use thiserror::Error;

use crate::Provider;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InvalidAccount {
    #[error("nom de compte invalide : lettres sans accent, chiffres et tirets seulement")]
    Name,
    #[error("le nom « {0} » est réservé au compte {0} par défaut")]
    Reserved(&'static str),
}

/// Le nom d'un compte, qui sert aussi de nom de fichier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountName(String);

impl AccountName {
    /// En minuscules : sur Mac, « Perso » et « perso » désigneraient le même fichier.
    pub fn new(name: &str) -> Result<Self, InvalidAccount> {
        let valid = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        valid
            .then(|| Self(name.to_ascii_lowercase()))
            .ok_or(InvalidAccount::Name)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Une boîte mail connectée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    name: AccountName,
    provider: Provider,
}

impl Account {
    pub fn new(name: AccountName, provider: Provider) -> Result<Self, InvalidAccount> {
        match Provider::from_name(name.as_str()) {
            Some(reserved) if reserved != provider => {
                Err(InvalidAccount::Reserved(reserved.name()))
            }
            _ => Ok(Self { name, provider }),
        }
    }

    /// Le compte utilisé sans `--account`, nommé comme son fournisseur.
    pub fn default_for(provider: Provider) -> Self {
        Self {
            name: AccountName(provider.name().to_owned()),
            provider,
        }
    }

    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_characters_and_ignores_case() {
        assert!(AccountName::new("../autre").is_err());
        assert!(AccountName::new("").is_err());
        assert_eq!(AccountName::new("Veille").unwrap().as_str(), "veille");
    }

    #[test]
    fn keeps_provider_names_for_their_default_account() {
        let gmail = AccountName::new("gmail").unwrap();

        assert!(Account::new(gmail.clone(), Provider::Outlook).is_err());
        assert_eq!(
            Account::new(gmail, Provider::Gmail).unwrap(),
            Account::default_for(Provider::Gmail)
        );
    }
}
