use std::time::Duration;

use application::{MailError, MailProvider};
use domain::Email;
use serde::Deserialize;

const GRAPH_URL: &str = "https://graph.microsoft.com/v1.0";
const MAX_PAGE_SIZE: usize = 100;

pub struct OutlookMailbox {
    base_url: String,
    access_token: String,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Page {
    value: Vec<Message>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    id: String,
    subject: Option<String>,
    from: Option<Sender>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sender {
    email_address: Option<Address>,
}

#[derive(Deserialize)]
struct Address {
    address: Option<String>,
}

// Implémenter `From` permet de convertir avec `Email::from(message)`.
impl From<Message> for Email {
    fn from(message: Message) -> Self {
        Self {
            id: message.id,
            sender: message
                .from
                .and_then(|from| from.email_address)
                .and_then(|email| email.address)
                .unwrap_or_default(),
            subject: message.subject.unwrap_or_default(),
        }
    }
}

impl OutlookMailbox {
    pub fn new(access_token: String) -> Self {
        Self::with_base_url(GRAPH_URL.to_owned(), access_token)
    }

    fn with_base_url(base_url: String, access_token: String) -> Self {
        Self {
            base_url,
            access_token,
            http: reqwest::Client::new(),
        }
    }

    async fn page(&self, url: &str) -> Result<Page, MailError> {
        self.http
            .get(url)
            .bearer_auth(&self.access_token)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(mail_error)?
            .json()
            .await
            .map_err(mail_error)
    }
}

impl MailProvider for OutlookMailbox {
    async fn latest(&self, limit: usize) -> Result<Vec<Email>, MailError> {
        let mut emails = Vec::new();
        let mut next = (limit > 0).then(|| {
            format!(
                "{}/me/mailFolders/inbox/messages?$select=id,from,subject\
                 &$orderby=receivedDateTime%20desc&$top={}",
                self.base_url,
                limit.min(MAX_PAGE_SIZE)
            )
        });

        while let Some(url) = next {
            let page = self.page(&url).await?;
            emails.extend(page.value.into_iter().map(Email::from));
            next = page.next_link.filter(|_| emails.len() < limit);
        }
        emails.truncate(limit);
        Ok(emails)
    }
}

fn mail_error(error: reqwest::Error) -> MailError {
    // L'adresse appelée est longue et n'aide pas à comprendre l'erreur.
    MailError(error.without_url().to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{header, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[tokio::test]
    async fn follows_pages_until_the_limit() {
        let server = MockServer::start().await;
        let first = json!({
            "value": [{
                "id": "1",
                "subject": "Billet",
                "from": {"emailAddress": {"address": "a@sncf.fr"}}
            }],
            "@odata.nextLink": format!("{}/page2", server.uri())
        });
        let second = json!({"value": [{"id": "2"}, {"id": "3"}]});

        for (route, body) in [
            ("/me/mailFolders/inbox/messages", first),
            ("/page2", second),
        ] {
            Mock::given(path(route))
                .and(header("authorization", "Bearer token"))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server)
                .await;
        }

        let mailbox = OutlookMailbox::with_base_url(server.uri(), "token".into());
        let emails = mailbox.latest(2).await.unwrap();

        assert_eq!(emails.len(), 2);
        assert_eq!(emails[0].sender, "a@sncf.fr");
        assert_eq!(emails[1].sender, "");
    }

    #[tokio::test]
    async fn reports_a_refused_request() {
        let server = MockServer::start().await;
        Mock::given(path("/me/mailFolders/inbox/messages"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;

        let mailbox = OutlookMailbox::with_base_url(server.uri(), "token".into());

        assert!(mailbox.latest(5).await.is_err());
    }
}
