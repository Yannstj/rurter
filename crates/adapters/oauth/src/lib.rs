mod callback;

use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, SystemTime};

use application::{AuthError, Authenticator, Token};
use oauth2::basic::{BasicClient, BasicErrorResponseType, BasicTokenResponse};
use oauth2::{
    AuthType, AuthUrl, ClientId, ClientSecret, CsrfToken, PkceCodeChallenge, RedirectUrl,
    RefreshToken, RequestTokenError, Scope, TokenResponse, TokenUrl, reqwest,
};
use tokio::net::TcpListener;

const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

pub struct OAuthAuthenticator {
    client_id: String,
    auth_url: &'static str,
    token_url: &'static str,
    scopes: &'static [&'static str],
    client_secret: Option<String>,
    extra_parameters: &'static [(&'static str, &'static str)],
    redirect_host: &'static str,
    listen_on: SocketAddr,
}

impl OAuthAuthenticator {
    pub fn outlook(client_id: String) -> Self {
        Self {
            client_id,
            auth_url: "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token",
            scopes: &[
                "https://graph.microsoft.com/Mail.ReadWrite",
                "offline_access",
            ],
            // Port 0 : le système choisit un port libre.
            listen_on: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            client_secret: None,
            // Laisse choisir le compte, pour ne pas connecter le mauvais sans le voir.
            extra_parameters: &[("prompt", "select_account")],
            redirect_host: "localhost",
        }
    }

    pub fn gmail(client_id: String, client_secret: Option<String>) -> Self {
        Self {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth",
            token_url: "https://oauth2.googleapis.com/token",
            scopes: &["https://www.googleapis.com/auth/gmail.modify"],
            client_secret,
            // Sans ces deux paramètres, Google ne donne pas de jeton de rafraîchissement.
            extra_parameters: &[
                ("access_type", "offline"),
                ("prompt", "select_account consent"),
            ],
            redirect_host: "127.0.0.1",
            ..Self::outlook(client_id)
        }
    }

    /// Adresse où attendre le retour du navigateur, à fixer dans un conteneur.
    pub fn listen_on(mut self, address: SocketAddr) -> Self {
        self.listen_on = address;
        self
    }

    fn client(&self) -> BasicClient {
        let client = BasicClient::new(ClientId::new(self.client_id.clone()))
            .set_auth_type(AuthType::RequestBody);
        match &self.client_secret {
            Some(secret) => client.set_client_secret(ClientSecret::new(secret.clone())),
            None => client,
        }
    }

    fn token_url(&self) -> Result<TokenUrl, AuthError> {
        TokenUrl::new(self.token_url.to_owned()).map_err(auth_error)
    }
}

impl Authenticator for OAuthAuthenticator {
    async fn authorize(&self) -> Result<Token, AuthError> {
        let listener = TcpListener::bind(self.listen_on)
            .await
            .map_err(auth_error)?;
        let port = listener.local_addr().map_err(auth_error)?.port();

        let client = self
            .client()
            .set_auth_uri(AuthUrl::new(self.auth_url.to_owned()).map_err(auth_error)?)
            .set_token_uri(self.token_url()?)
            .set_redirect_uri(
                RedirectUrl::new(format!("http://{}:{port}", self.redirect_host))
                    .map_err(auth_error)?,
            );

        // PKCE : prouve que celui qui échange le code est celui qui a lancé la connexion.
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let mut request = client
            .authorize_url(CsrfToken::new_random)
            .add_scopes(
                self.scopes
                    .iter()
                    .map(|scope| Scope::new((*scope).to_owned())),
            )
            .set_pkce_challenge(challenge);
        for (name, value) in self.extra_parameters {
            request = request.add_extra_param(*name, *value);
        }
        let (url, state) = request.url();

        println!("Ouvre cette adresse si le navigateur ne s'ouvre pas :\n{url}");
        // Échec sans conséquence : l'adresse est affichée juste au-dessus.
        let _ = open::that(url.as_str());

        let code = tokio::time::timeout(LOGIN_TIMEOUT, callback::wait_for_code(&listener, &state))
            .await
            .map_err(|_| AuthError("délai de connexion dépassé".to_owned()))??;

        let response = client
            .exchange_code(code)
            .set_pkce_verifier(verifier)
            .request_async(&http_client()?)
            .await
            .map_err(auth_error)?;

        Ok(to_token(&response))
    }

    async fn refresh(&self, refresh_token: &str) -> Result<Option<Token>, AuthError> {
        let response = self
            .client()
            .set_token_uri(self.token_url()?)
            .exchange_refresh_token(&RefreshToken::new(refresh_token.to_owned()))
            .request_async(&http_client()?)
            .await;

        match response {
            Ok(response) => Ok(Some(to_token(&response))),
            // `invalid_grant` : Microsoft ne reconnaît plus la session.
            Err(RequestTokenError::ServerResponse(refusal))
                if *refusal.error() == BasicErrorResponseType::InvalidGrant =>
            {
                Ok(None)
            }
            Err(error) => Err(auth_error(error)),
        }
    }
}

fn http_client() -> Result<reqwest::Client, AuthError> {
    reqwest::ClientBuilder::new()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(auth_error)
}

fn to_token(response: &BasicTokenResponse) -> Token {
    Token {
        access_token: response.access_token().secret().clone(),
        refresh_token: response.refresh_token().map(|token| token.secret().clone()),
        expires_at: response.expires_in().map(|delay| SystemTime::now() + delay),
    }
}

fn auth_error(error: impl ToString) -> AuthError {
    AuthError(error.to_string())
}
