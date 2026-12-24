use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserId(String);

#[derive(Debug, Error)]
#[error("identifiant utilisateur invalide")]
pub struct InvalidUserId;

impl UserId {
    /// L'identifiant sert de nom de dossier : on refuse tout ce qui pourrait en sortir (`../`).
    pub fn new(id: &str) -> Result<Self, InvalidUserId> {
        let valid = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        valid.then(|| Self(id.to_owned())).ok_or(InvalidUserId)
    }

    /// Utilisateur unique de la ligne de commande.
    pub fn local() -> Self {
        Self("local".to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_characters() {
        assert!(UserId::new("../autre").is_err());
        assert!(UserId::new("").is_err());
        assert!(UserId::new("00000000-0000-0000-0000-000000000001").is_ok());
    }
}
