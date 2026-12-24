use std::time::Duration;

use application::AuthError;
use oauth2::url::Url;
use oauth2::{AuthorizationCode, CsrfToken};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::auth_error;

const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// Petit serveur HTTP qui attend le retour du navigateur après la connexion.
pub(crate) async fn wait_for_code(
    listener: &TcpListener,
    state: &CsrfToken,
) -> Result<AuthorizationCode, AuthError> {
    loop {
        let (stream, _) = listener.accept().await.map_err(auth_error)?;
        let mut stream = BufReader::new(stream);
        let mut request_line = String::new();
        // Les navigateurs ouvrent parfois des connexions vides : on les abandonne.
        let read = tokio::time::timeout(READ_TIMEOUT, stream.read_line(&mut request_line)).await;
        if !matches!(read, Ok(Ok(_))) {
            continue;
        }
        let Some(result) = parse_callback(&request_line, state.secret()) else {
            continue;
        };

        let message = match result {
            Ok(_) => "Connexion reçue, tu peux fermer cet onglet.",
            Err(_) => "La connexion a échoué, retourne au terminal.",
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{message}",
            message.len()
        );
        // La page n'est qu'un confort : le code est déjà là même si l'envoi échoue.
        let _ = stream.write_all(response.as_bytes()).await;

        return result.map(AuthorizationCode::new);
    }
}

/// `None` : requête sans rapport avec la connexion (ex. `/favicon.ico`).
fn parse_callback(request_line: &str, state: &str) -> Option<Result<String, AuthError>> {
    let target = request_line.split_whitespace().nth(1)?;
    let url = Url::parse("http://localhost").ok()?.join(target).ok()?;
    let param = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };

    // Un `state` différent signifie que la requête ne vient pas de notre connexion.
    if param("state")? != state {
        return None;
    }
    if let Some(error) = param("error") {
        return Some(Err(AuthError(param("error_description").unwrap_or(error))));
    }
    param("code").map(Ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(target: &str) -> Option<Result<String, AuthError>> {
        parse_callback(&format!("GET {target} HTTP/1.1\r\n"), "secret")
    }

    #[test]
    fn extracts_the_code() {
        assert_eq!(parse("/?code=a%2Fb&state=secret").unwrap().unwrap(), "a/b");
    }

    #[test]
    fn ignores_unrelated_or_forged_requests() {
        assert!(parse("/favicon.ico").is_none());
        assert!(parse("/?code=abc&state=autre").is_none());
    }

    #[test]
    fn reports_a_refused_login() {
        assert!(
            parse("/?error=access_denied&state=secret")
                .unwrap()
                .is_err()
        );
    }
}
