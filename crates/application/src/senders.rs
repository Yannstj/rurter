use std::collections::HashMap;

use domain::{Category, Email, RuleSet};

use crate::{MailError, MailProvider};

pub struct SenderCount {
    pub sender: String,
    pub sender_name: String,
    pub count: usize,
    pub category: Option<Category>,
}

pub async fn top_senders(
    mailbox: &impl MailProvider,
    rules: &RuleSet,
    limit: usize,
) -> Result<Vec<SenderCount>, MailError> {
    // Une même adresse peut envoyer sous plusieurs noms : on les compte à part.
    let mut counts: HashMap<(String, String), usize> = HashMap::new();
    for email in mailbox.latest(limit).await? {
        // `entry` insère 0 si la clé est absente, puis on incrémente la valeur en place.
        *counts
            .entry((email.sender.to_lowercase(), email.sender_name))
            .or_default() += 1;
    }

    let mut senders: Vec<SenderCount> = counts
        .into_iter()
        .map(|((sender, sender_name), count)| {
            let sample = Email {
                id: String::new(),
                sender: sender.clone(),
                sender_name: sender_name.clone(),
                subject: String::new(),
            };
            SenderCount {
                category: rules.classify(&sample).cloned(),
                sender,
                sender_name,
                count,
            }
        })
        .collect();
    senders.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| (&a.sender, &a.sender_name).cmp(&(&b.sender, &b.sender_name)))
    });
    Ok(senders)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeMailbox;

    impl MailProvider for FakeMailbox {
        async fn latest(&self, _: usize) -> Result<Vec<Email>, MailError> {
            Ok(["rare@a.fr", "Bavard@a.fr", "bavard@a.fr"]
                .map(|sender| Email {
                    id: sender.into(),
                    sender: sender.into(),
                    sender_name: String::new(),
                    subject: String::new(),
                })
                .to_vec())
        }
    }

    #[tokio::test]
    async fn counts_senders_from_the_most_frequent() {
        let senders = top_senders(&FakeMailbox, &RuleSet::default(), 10)
            .await
            .unwrap();

        assert_eq!(senders[0].sender, "bavard@a.fr");
        assert_eq!(senders[0].count, 2);
        assert_eq!(senders[1].count, 1);
    }
}
