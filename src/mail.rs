use application::{Folder, MailError, MailOrganizer, MailProvider, MoveOutcome, Target};
use domain::Email;
use gmail::GmailMailbox;
use outlook::OutlookMailbox;

/// La boîte choisie au lancement : un `enum` qui transmet chaque appel au bon adapter.
pub enum AnyMailbox {
    Outlook(OutlookMailbox),
    Gmail(GmailMailbox),
}

impl MailProvider for AnyMailbox {
    async fn latest(&self, limit: usize) -> Result<Vec<Email>, MailError> {
        match self {
            Self::Outlook(mailbox) => mailbox.latest(limit).await,
            Self::Gmail(mailbox) => mailbox.latest(limit).await,
        }
    }
}

impl MailOrganizer for AnyMailbox {
    async fn folders(&self) -> Result<Vec<Folder>, MailError> {
        match self {
            Self::Outlook(mailbox) => mailbox.folders().await,
            Self::Gmail(mailbox) => mailbox.folders().await,
        }
    }

    async fn create_folder(&self, name: &str) -> Result<Folder, MailError> {
        match self {
            Self::Outlook(mailbox) => mailbox.create_folder(name).await,
            Self::Gmail(mailbox) => mailbox.create_folder(name).await,
        }
    }

    async fn move_email(
        &self,
        email_id: &str,
        target: Target<'_>,
    ) -> Result<MoveOutcome, MailError> {
        match self {
            Self::Outlook(mailbox) => mailbox.move_email(email_id, target).await,
            Self::Gmail(mailbox) => mailbox.move_email(email_id, target).await,
        }
    }
}
