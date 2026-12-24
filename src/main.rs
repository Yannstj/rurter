mod rules;

use std::env;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use application::{ListedEmail, Provider, UserId};
use clap::{Parser, Subcommand};
use oauth::OAuthAuthenticator;
use outlook::OutlookMailbox;
use token_file::FileTokenStore;

#[derive(Parser)]
#[command(about = "Trieur de mails")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Se connecter à sa boîte Outlook / Hotmail
    Login,
    /// Afficher les derniers mails et leur catégorie, sans rien modifier
    List {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long, default_value = "rules.toml")]
        rules: PathBuf,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    // Le fichier `.env` est facultatif.
    let _ = dotenvy::dotenv();

    let store = FileTokenStore::new(data_dir()?);
    let user = UserId::local();

    match cli.command {
        Command::Login => {
            application::login(&authenticator()?, &store, &user, Provider::Outlook).await?;
            println!("Connexion enregistrée.");
        }
        Command::List { limit, rules } => list(&store, &user, limit, &rules).await?,
    }
    Ok(())
}

async fn list(store: &FileTokenStore, user: &UserId, limit: usize, rules: &Path) -> Result<()> {
    let rules = rules::load(rules)?;
    let token =
        application::access_token(&authenticator()?, store, user, Provider::Outlook).await?;
    let mailbox = OutlookMailbox::new(token);

    for ListedEmail { email, category } in application::list_inbox(&mailbox, &rules, limit).await? {
        let category = category.map_or_else(|| "?".to_owned(), |category| category.0);
        println!(
            "[{category}] {} : {}",
            printable(&email.sender),
            printable(&email.subject)
        );
    }
    Ok(())
}

/// Un objet de mail vient de l'extérieur : sans ce filtre, il pourrait piloter le terminal.
fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn authenticator() -> Result<OAuthAuthenticator> {
    let client_id = env::var("AZURE_CLIENT_ID")
        .context("AZURE_CLIENT_ID manquant (variable d'environnement ou fichier .env)")?;
    Ok(OAuthAuthenticator::outlook(client_id))
}

fn data_dir() -> Result<PathBuf> {
    if let Some(directory) = env::var_os("RURTER_DATA_DIR") {
        return Ok(directory.into());
    }
    let config = dirs::config_dir().context("dossier de configuration introuvable")?;
    Ok(config.join("rurter"))
}
