use std::time::SystemTime;

/// Qui a choisi la destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub email_id: String,
    pub sender: String,
    pub subject: String,
    pub destination: String,
    pub source: Source,
    pub decided_at: SystemTime,
}
