#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category(pub String);

impl Category {
    /// Nom réservé : ces mails partent au courrier indésirable.
    pub const JUNK: &'static str = "Indésirables";

    pub fn is_junk(&self) -> bool {
        self.0.to_lowercase() == Self::JUNK.to_lowercase()
    }
}
