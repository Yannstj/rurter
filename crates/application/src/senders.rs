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
    let emails = mailbox.latest(limit).await?;
    Ok(count_senders(
        emails
            .iter()
            .map(|email| (email, rules.classify(email).cloned())),
    ))
}

/// Du plus fréquent au moins fréquent. Chaque mail arrive avec sa catégorie, s'il en a une.
pub fn count_senders<'a>(
    emails: impl IntoIterator<Item = (&'a Email, Option<Category>)>,
) -> Vec<SenderCount> {
    // Une même adresse peut envoyer sous plusieurs noms : on les compte à part.
    let mut counts: HashMap<(String, String), (usize, Option<Category>)> = HashMap::new();
    for (email, category) in emails {
        let key = (email.sender.to_lowercase(), email.sender_name.clone());
        // `entry` insère la valeur si la clé est absente, puis on la modifie en place.
        let unmatched = category.is_none();
        let (count, known) = counts.entry(key).or_insert((0, category));
        *count += 1;
        // Un seul mail sans règle suffit : l'expéditeur reste à classer.
        if unmatched {
            *known = None;
        }
    }

    let mut senders: Vec<SenderCount> = counts
        .into_iter()
        .map(|((sender, sender_name), (count, category))| SenderCount {
            sender,
            sender_name,
            count,
            category,
        })
        .collect();
    senders.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| (&a.sender, &a.sender_name).cmp(&(&b.sender, &b.sender_name)))
    });
    senders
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
