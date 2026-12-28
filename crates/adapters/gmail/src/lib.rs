use std::sync::Arc;
use std::time::Duration;

use application::{
    EmailCache, Folder, MailError, MailOrganizer, MailProvider, MoveOutcome, NoCache, NoProgress,
    Progress, Step, StoreError, Target,
};
use domain::Email;
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

const GMAIL_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
const MAX_PAGE_SIZE: usize = 500;
const MAX_ATTEMPTS: u32 = 7;

pub struct GmailMailbox {
    base_url: String,
    access_token: String,
    http: reqwest::Client,
    /// Première attente quand Google demande de ralentir, doublée à chaque essai.
    backoff: Duration,
    // `Arc<dyn …>` : n'importe quel affichage, partagé sans être copié.
    progress: Arc<dyn Progress>,
    cache: Arc<dyn EmailCache>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessageList {
    // Absent quand la liste est vide.
    #[serde(default)]
    messages: Vec<MessageRef>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct MessageRef {
    id: String,
}

#[derive(Deserialize)]
struct Message {
    id: String,
    payload: Option<Payload>,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(default)]
    headers: Vec<Header>,
}

#[derive(Deserialize)]
struct Header {
    name: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    email_address: String,
}

#[derive(Deserialize)]
struct LabelList {
    labels: Vec<Label>,
}

#[derive(Deserialize)]
struct Label {
    id: String,
    name: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}

impl From<Message> for Email {
    fn from(message: Message) -> Self {
        let headers = message.payload.map(|payload| payload.headers);
        let header = |name: &str| {
            headers
                .iter()
                .flatten()
                .find(|header| header.name.eq_ignore_ascii_case(name))
                .map_or("", |header| header.value.as_str())
        };
        Self {
            sender: address(header("From")).to_owned(),
            sender_name: display_name(header("From")).to_owned(),
            subject: header("Subject").to_owned(),
            id: message.id,
        }
    }
}

/// Extrait `a@b.fr` de `Nom <a@b.fr>`.
fn address(from: &str) -> &str {
    from.rsplit_once('<')
        .and_then(|(_, rest)| rest.split_once('>'))
        .map_or(from, |(address, _)| address)
        .trim()
}

/// Extrait `Nom` de `"Nom" <a@b.fr>`.
fn display_name(from: &str) -> &str {
    from.rsplit_once('<')
        .map_or("", |(name, _)| name.trim().trim_matches('"'))
}

impl GmailMailbox {
    pub fn new(access_token: String) -> Self {
        Self {
            base_url: GMAIL_URL.to_owned(),
            access_token,
            http: reqwest::Client::new(),
            backoff: Duration::from_secs(1),
            progress: Arc::new(NoProgress),
            cache: Arc::new(NoCache),
        }
    }

    pub fn reporting(mut self, progress: Arc<dyn Progress>) -> Self {
        self.progress = progress;
        self
    }

    /// Les mails déjà dans `cache` ne sont pas redemandés à Google.
    pub fn caching(mut self, cache: Arc<dyn EmailCache>) -> Self {
        self.cache = cache;
        self
    }

    /// L'adresse de la boîte connectée.
    pub async fn address(&self) -> Result<String, MailError> {
        let url = format!("{}/profile", self.base_url);
        let profile: Profile = self.read(self.http.get(url)).await?;
        Ok(profile.email_address)
    }

    /// Envoie la requête, en patientant si Google demande de ralentir.
    async fn send(&self, request: RequestBuilder) -> Result<Response, MailError> {
        let request = request
            .bearer_auth(&self.access_token)
            .timeout(Duration::from_secs(30));

        let mut delay = self.backoff;
        let mut attempt = 1;
        loop {
            let copy = request
                .try_clone()
                .ok_or_else(|| MailError("requête impossible à répéter".to_owned()))?;
            let response = copy.send().await.map_err(mail_error)?;
            let status = response.status();

            if !matches!(
                status,
                StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED
            ) {
                return Ok(response);
            }
            let body = response.text().await.unwrap_or_default();
            // Google signale aussi un débit trop élevé par un 403.
            let lower = body.to_lowercase();
            let too_fast = status == StatusCode::TOO_MANY_REQUESTS
                || lower.contains("ratelimit")
                || lower.contains("rate_limit");
            if !too_fast || attempt >= MAX_ATTEMPTS {
                return Err(MailError(format!("Gmail a refusé ({status}) : {body}")));
            }
            tokio::time::sleep(delay).await;
            delay *= 2;
            attempt += 1;
        }
    }

    async fn read<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, MailError> {
        checked(self.send(request).await?)?
            .json()
            .await
            .map_err(mail_error)
    }

    /// `None` si le mail a disparu depuis qu'il a été listé.
    async fn message(&self, id: &str) -> Result<Option<Email>, MailError> {
        let url = format!(
            "{}/messages/{id}?format=metadata&metadataHeaders=From&metadataHeaders=Subject",
            self.base_url
        );
        let response = self.send(self.http.get(url)).await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let message: Message = checked(response)?.json().await.map_err(mail_error)?;
        Ok(Some(message.into()))
    }
}

impl MailProvider for GmailMailbox {
    async fn latest(&self, limit: usize) -> Result<Vec<Email>, MailError> {
        let mut ids = Vec::new();
        let mut page_token: Option<String> = None;
        while ids.len() < limit {
            let mut url = format!(
                "{}/messages?labelIds=INBOX&maxResults={}",
                self.base_url,
                (limit - ids.len()).min(MAX_PAGE_SIZE)
            );
            if let Some(token) = &page_token {
                url.push_str(&format!("&pageToken={token}"));
            }
            let page: MessageList = self.read(self.http.get(url)).await?;
            ids.extend(page.messages.into_iter().map(|message| message.id));
            page_token = page.next_page_token;
            if page_token.is_none() {
                break;
            }
        }
        // Toute la boîte a été listée : ce qui n'y est plus peut être oublié.
        let whole_inbox = limit > 0 && page_token.is_none() && ids.len() <= limit;
        ids.truncate(limit);
        if whole_inbox {
            self.cache.keep_only(&ids).map_err(cache_error)?;
        }
        let mut known = self.cache.known().map_err(cache_error)?;

        // La liste ne donne que des identifiants : chaque mail demande une requête.
        let mut emails = Vec::with_capacity(ids.len());
        let total = ids.len();
        for (index, id) in ids.into_iter().enumerate() {
            let email = match known.remove(&id) {
                Some(email) => Some(email),
                None => {
                    let email = self.message(&id).await?;
                    // Gardé aussitôt : une lecture interrompue reprendra où elle en était.
                    if let Some(email) = &email {
                        self.cache.remember(email).map_err(cache_error)?;
                    }
                    email
                }
            };
            emails.extend(email);
            self.progress.advance(Step::Reading, index + 1, total);
        }
        Ok(emails)
    }
}

impl MailOrganizer for GmailMailbox {
    /// Les libellés créés par l'utilisateur, qui tiennent lieu de dossiers.
    async fn folders(&self) -> Result<Vec<Folder>, MailError> {
        let url = format!("{}/labels", self.base_url);
        let list: LabelList = self.read(self.http.get(url)).await?;
        Ok(list
            .labels
            .into_iter()
            .filter(|label| label.kind.as_deref() == Some("user"))
            .map(|label| Folder {
                id: label.id,
                name: label.name,
            })
            .collect())
    }

    async fn create_folder(&self, name: &str) -> Result<Folder, MailError> {
        let request = self
            .http
            .post(format!("{}/labels", self.base_url))
            .json(&json!({ "name": name }));
        let label: Label = self.read(request).await?;
        Ok(Folder {
            id: label.id,
            name: label.name,
        })
    }

    async fn move_email(
        &self,
        email_id: &str,
        target: Target<'_>,
    ) -> Result<MoveOutcome, MailError> {
        let (add, remove) = match target {
            Target::Folder(label) => (vec![label], vec!["INBOX"]),
            Target::Junk => (vec!["SPAM"], vec!["INBOX"]),
            Target::Inbox { folder } => (
                vec!["INBOX"],
                std::iter::once("SPAM").chain(folder).collect(),
            ),
        };
        let request = self
            .http
            .post(format!("{}/messages/{email_id}/modify", self.base_url))
            .json(&json!({ "addLabelIds": add, "removeLabelIds": remove }));

        let response = self.send(request).await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(MoveOutcome::Gone);
        }
        checked(response)?;
        Ok(MoveOutcome::Moved)
    }
}

fn checked(response: Response) -> Result<Response, MailError> {
    response.error_for_status().map_err(mail_error)
}

fn cache_error(error: StoreError) -> MailError {
    MailError(error.to_string())
}

fn mail_error(error: reqwest::Error) -> MailError {
    MailError(error.without_url().to_string())
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{body_json, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use std::collections::HashMap;

    use super::*;

    fn mailbox(server: &MockServer) -> GmailMailbox {
        GmailMailbox {
            base_url: server.uri(),
            backoff: Duration::ZERO,
            ..GmailMailbox::new("token".into())
        }
    }

    fn ok(body: serde_json::Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(body)
    }

    #[test]
    fn extracts_the_address_from_a_named_sender() {
        assert_eq!(address("\"Nom <pro>\" <a@b.fr>"), "a@b.fr");
        assert_eq!(address("a@b.fr"), "a@b.fr");
    }

    #[tokio::test]
    async fn reads_inbox_emails_and_skips_vanished_ones() {
        let server = MockServer::start().await;
        Mock::given(path("/messages"))
            .and(query_param("labelIds", "INBOX"))
            .respond_with(ok(json!({"messages": [{"id": "1"}, {"id": "2"}]})))
            .mount(&server)
            .await;
        Mock::given(path("/messages/1"))
            .respond_with(ok(json!({"id": "1", "payload": {"headers": [
                {"name": "From", "value": "SNCF <a@sncf.fr>"},
                {"name": "subject", "value": "Billet"}
            ]}})))
            .mount(&server)
            .await;
        Mock::given(path("/messages/2"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;

        let emails = mailbox(&server).latest(10).await.unwrap();

        assert_eq!(emails.len(), 1);
        assert_eq!(emails[0].sender, "a@sncf.fr");
        assert_eq!(emails[0].subject, "Billet");
    }

    struct OneKnownEmail;

    impl EmailCache for OneKnownEmail {
        fn known(&self) -> Result<HashMap<String, Email>, StoreError> {
            let email = Email {
                id: "1".into(),
                sender: "a@b.fr".into(),
                sender_name: String::new(),
                subject: String::new(),
            };
            Ok(HashMap::from([(email.id.clone(), email)]))
        }

        fn remember(&self, _: &Email) -> Result<(), StoreError> {
            unreachable!("rien de nouveau à garder")
        }

        fn keep_only(&self, ids: &[String]) -> Result<(), StoreError> {
            assert_eq!(ids, ["1"]);
            Ok(())
        }
    }

    #[tokio::test]
    async fn does_not_download_a_known_email() {
        let server = MockServer::start().await;
        Mock::given(path("/messages"))
            .respond_with(ok(json!({"messages": [{"id": "1"}]})))
            .mount(&server)
            .await;

        // Aucune réponse prévue pour `/messages/1` : le demander ne donnerait rien.
        let mailbox = mailbox(&server).caching(Arc::new(OneKnownEmail));
        let emails = mailbox.latest(10).await.unwrap();

        assert_eq!(emails[0].sender, "a@b.fr");
    }

    #[tokio::test]
    async fn restores_an_email_after_being_asked_to_slow_down() {
        let server = MockServer::start().await;
        Mock::given(path("/messages/1/modify"))
            .respond_with(ResponseTemplate::new(403).set_body_string("userRateLimitExceeded"))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/messages/1/modify"))
            .and(body_json(json!({
                "addLabelIds": ["INBOX"],
                "removeLabelIds": ["SPAM", "Label_1"]
            })))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;

        let target = Target::Inbox {
            folder: Some("Label_1"),
        };
        let outcome = mailbox(&server).move_email("1", target).await;

        assert_eq!(outcome.unwrap(), MoveOutcome::Moved);
    }

    #[tokio::test]
    async fn keeps_only_user_labels_as_folders() {
        let server = MockServer::start().await;
        Mock::given(path("/labels"))
            .respond_with(ok(json!({"labels": [
                {"id": "IMPORTANT", "name": "IMPORTANT", "type": "system"},
                {"id": "Label_1", "name": "Voyage", "type": "user"}
            ]})))
            .mount(&server)
            .await;

        let folders = mailbox(&server).folders().await.unwrap();

        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].name, "Voyage");
    }
}
