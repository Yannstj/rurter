use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Outlook,
    Gmail,
}

impl Provider {
    /// Nom stable, utilisé dans les noms de fichiers et dans la base.
    pub fn name(self) -> &'static str {
        match self {
            Provider::Outlook => "outlook",
            Provider::Gmail => "gmail",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Provider::Outlook, Provider::Gmail]
            .into_iter()
            .find(|provider| provider.name() == name)
    }
}

// Pas de `Debug` : les jetons ne doivent pas pouvoir finir dans un log.
#[derive(Clone, PartialEq, Eq)]
pub struct Token {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<SystemTime>,
}
