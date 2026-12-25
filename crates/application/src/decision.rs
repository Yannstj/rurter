use std::time::SystemTime;

use crate::Provider;

/// Qui a choisi la destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub provider: Provider,
    /// Commun à tous les mails déplacés par un même tri.
    pub run_id: i64,
    pub email_id: String,
    pub sender: String,
    pub subject: String,
    pub destination: String,
    pub source: Source,
    pub decided_at: SystemTime,
    pub undone: bool,
}
