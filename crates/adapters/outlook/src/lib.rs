use std::sync::Arc;
use std::time::Duration;

use application::{
    Folder, MailError, MailOrganizer, MailProvider, MoveOutcome, NoProgress, Progress, Step, Target,
};
use domain::Email;
use reqwest::header::RETRY_AFTER;
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

const GRAPH_URL: &str = "https://graph.microsoft.com/v1.0";
const MAX_PAGE_SIZE: usize = 100;
const MAX_ATTEMPTS: u32 = 5;

pub struct OutlookMailbox {
    base_url: String,
    access_token: String,
    http: reqwest::Client,
    progress: Arc<dyn Progress>,
}

// `<T>` : la même structure sert pour les pages de mails et de dossiers.
#[derive(Deserialize)]
struct Page<T> {
    value: Vec<T>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FolderDto {
    id: String,
    display_name: String,
}

impl From<FolderDto> for Folder {
    fn from(folder: FolderDto) -> Self {
        Self {
            id: folder.id,
            name: folder.display_name,
        }
    }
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
    name: Option<String>,
    address: Option<String>,
}

// Implémenter `From` permet de convertir avec `Email::from(message)`.
impl From<Message> for Email {
    fn from(message: Message) -> Self {
        let (name, address) = message
            .from
            .and_then(|from| from.email_address)
            .map(|email| (email.name, email.address))
            .unwrap_or_default();
        Self {
            id: message.id,
            sender: address.unwrap_or_default(),
            sender_name: name.unwrap_or_default(),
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
            progress: Arc::new(NoProgress),
        }
    }

    pub fn reporting(mut self, progress: Arc<dyn Progress>) -> Self {
        self.progress = progress;
        self
    }

    /// Envoie la requête, en patientant si Microsoft demande de ralentir (429).
    async fn send(&self, request: RequestBuilder) -> Result<Response, MailError> {
        let request = request
            .bearer_auth(&self.access_token)
            // Sans cela, Outlook change l'identifiant d'un mail quand on le déplace.
            .header("Prefer", "IdType=\"ImmutableId\"")
            .timeout(Duration::from_secs(30));

        let mut attempt = 1;
        loop {
            // Envoyer consomme la requête : on en envoie une copie pour pouvoir recommencer.
            let copy = request
                .try_clone()
                .ok_or_else(|| MailError("requête impossible à répéter".to_owned()))?;
            let response = copy.send().await.map_err(mail_error)?;

            match response.status() {
                StatusCode::TOO_MANY_REQUESTS if attempt < MAX_ATTEMPTS => {
                    tokio::time::sleep(retry_delay(&response)).await;
                    attempt += 1;
                }
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    return Err(MailError(
                        "accès refusé : relance `rurter login`".to_owned(),
                    ));
                }
                _ => return Ok(response),
            }
        }
    }

    async fn read<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, MailError> {
        checked(self.send(request).await?)?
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
            let page: Page<Message> = self.read(self.http.get(url)).await?;
            emails.extend(page.value.into_iter().map(Email::from));
            next = page.next_link.filter(|_| emails.len() < limit);

            // Tant qu'il reste des pages, on vise la limite ; à la fin, le nombre réel.
            let done = emails.len().min(limit);
            let total = if next.is_some() { limit } else { done };
            self.progress.advance(Step::Reading, done, total);
        }
        emails.truncate(limit);
        Ok(emails)
    }
}

impl MailOrganizer for OutlookMailbox {
    async fn folders(&self) -> Result<Vec<Folder>, MailError> {
        let mut folders = Vec::new();
        let mut next = Some(format!(
            "{}/me/mailFolders?$select=id,displayName&$top={MAX_PAGE_SIZE}",
            self.base_url
        ));

        while let Some(url) = next {
            let page: Page<FolderDto> = self.read(self.http.get(url)).await?;
            folders.extend(page.value.into_iter().map(Folder::from));
            next = page.next_link;
        }
        Ok(folders)
    }

    async fn create_folder(&self, name: &str) -> Result<Folder, MailError> {
        let request = self
            .http
            .post(format!("{}/me/mailFolders", self.base_url))
            .json(&json!({ "displayName": name }));
        let folder: FolderDto = self.read(request).await?;
        Ok(folder.into())
    }

    async fn move_email(
        &self,
        email_id: &str,
        target: Target<'_>,
    ) -> Result<MoveOutcome, MailError> {
        let destination = match target {
            // Noms que Microsoft réserve à ses dossiers, quelle que soit la langue.
            Target::Inbox { .. } => "inbox",
            Target::Junk => "junkemail",
            Target::Folder(id) => id,
        };
        let request = self
            .http
            .post(format!("{}/me/messages/{email_id}/move", self.base_url))
            .json(&json!({ "destinationId": destination }));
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

fn retry_delay(response: &Response) -> Duration {
    let seconds = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .unwrap_or(2);
    Duration::from_secs(seconds.min(60))
}

fn mail_error(error: reqwest::Error) -> MailError {
    // L'adresse appelée est longue et n'aide pas à comprendre l'erreur.
    MailError(error.without_url().to_string())
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{body_json, header, path};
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

    #[tokio::test]
    async fn retries_a_move_when_asked_to_slow_down() {
        let server = MockServer::start().await;
        let route = "/me/messages/1/move";
        Mock::given(path(route))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path(route))
            .and(header("prefer", "IdType=\"ImmutableId\""))
            .and(body_json(json!({"destinationId": "junkemail"})))
            .respond_with(ResponseTemplate::new(201))
            .expect(1)
            .mount(&server)
            .await;

        let mailbox = OutlookMailbox::with_base_url(server.uri(), "token".into());

        assert!(mailbox.move_email("1", Target::Junk).await.is_ok());
    }

    #[tokio::test]
    async fn reports_a_vanished_email() {
        let server = MockServer::start().await;
        Mock::given(path("/me/messages/1/move"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;

        let mailbox = OutlookMailbox::with_base_url(server.uri(), "token".into());
        let outcome = mailbox
            .move_email("1", Target::Inbox { folder: None })
            .await
            .unwrap();

        assert_eq!(outcome, MoveOutcome::Gone);
    }
}
