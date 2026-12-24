use std::env;
use std::path::PathBuf;

use anyhow::{Context, Result};
use application::{Provider, UserId};
use clap::{Parser, Subcommand};
use oauth::OAuthAuthenticator;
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
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    // Le fichier `.env` est facultatif.
    let _ = dotenvy::dotenv();

    match cli.command {
        Command::Login => {
            let client_id = env::var("AZURE_CLIENT_ID")
                .context("AZURE_CLIENT_ID manquant (variable d'environnement ou fichier .env)")?;
            let authenticator = OAuthAuthenticator::outlook(client_id);
            let store = FileTokenStore::new(data_dir()?);

            application::login(&authenticator, &store, &UserId::local(), Provider::Outlook).await?;
            println!("Connexion enregistrée.");
        }
    }
    Ok(())
}

fn data_dir() -> Result<PathBuf> {
    if let Some(directory) = env::var_os("RURTER_DATA_DIR") {
        return Ok(directory.into());
    }
    let config = dirs::config_dir().context("dossier de configuration introuvable")?;
    Ok(config.join("rurter"))
}
