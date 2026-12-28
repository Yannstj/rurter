use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result};
use application::Account;

/// Les noms affichés à la place des noms de compte, par exemple `perso = "Pro"`.
/// Ils viennent d'un fichier non versionné : ils sont propres à chacun.
pub struct Labels(HashMap<String, String>);

impl Labels {
    pub fn load(path: &Path) -> Result<Self> {
        let content = match fs::read_to_string(path) {
            Ok(content) => content,
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error).context("lecture des noms de comptes impossible"),
        };
        toml::from_str(&content)
            .map(Self)
            .with_context(|| format!("{} invalide", path.display()))
    }

    /// Sans nom choisi, celui du compte avec une majuscule.
    pub fn of(&self, account: &Account) -> String {
        if let Some(label) = self.0.get(account.name()) {
            return label.clone();
        }
        let mut letters = account.name().chars();
        letters
            .next()
            .map(|first| first.to_ascii_uppercase().to_string() + letters.as_str())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use application::Provider;

    use super::*;

    #[test]
    fn uses_the_chosen_label_or_capitalizes_the_name() {
        let labels = Labels(HashMap::from([("gmail".to_owned(), "Media".to_owned())]));

        assert_eq!(labels.of(&Account::default_for(Provider::Gmail)), "Media");
        assert_eq!(
            labels.of(&Account::default_for(Provider::Outlook)),
            "Outlook"
        );
    }
}
