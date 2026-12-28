use domain::{Category, Email, RuleSet};

use crate::{MailError, MailProvider};

pub struct ListedEmail {
    pub email: Email,
    pub category: Option<Category>,
}

pub async fn list_inbox(
    mailbox: &impl MailProvider,
    rules: &RuleSet,
    limit: usize,
) -> Result<Vec<ListedEmail>, MailError> {
    let emails = mailbox.latest(limit).await?;
    Ok(emails
        .into_iter()
        .map(|email| ListedEmail {
            category: rules.classify(&email).cloned(),
            email,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use domain::{Matcher, Rule};

    use super::*;

    struct FakeMailbox;

    impl MailProvider for FakeMailbox {
        async fn latest(&self, _: usize) -> Result<Vec<Email>, MailError> {
            Ok(["a@sncf.fr", "b@autre.fr"]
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
    async fn attaches_the_category_found_by_the_rules() {
        let rules = RuleSet::new(vec![Rule {
            matcher: Matcher::Domain("sncf.fr".into()),
            category: Category("Voyage".into()),
        }]);

        let listed = list_inbox(&FakeMailbox, &rules, 2).await.unwrap();

        assert_eq!(listed[0].category, Some(Category("Voyage".into())));
        assert_eq!(listed[1].category, None);
    }
}
