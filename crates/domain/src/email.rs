#[derive(Debug, Clone)]
pub struct Email {
    pub id: String,
    pub sender: String,
    /// Le nom affiché à côté de l'adresse, vide s'il n'y en a pas.
    pub sender_name: String,
    pub subject: String,
}

impl Email {
    // `Option<&str>` : le domaine peut manquer, et on le prête depuis `sender` sans le copier.
    pub fn sender_domain(&self) -> Option<&str> {
        self.sender.rsplit_once('@').map(|(_, domain)| domain)
    }
}
