mod rules;

use std::env;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use application::{Destination, ListedEmail, Provider, SortPlan, UserId};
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
    /// Afficher les expéditeurs les plus fréquents, pour écrire les règles
    Senders {
        /// Nombre de mails analysés
        #[arg(long, default_value_t = 500)]
        limit: usize,
        /// Nombre d'expéditeurs affichés
        #[arg(long, default_value_t = 30)]
        top: usize,
        #[arg(long, default_value = "rules.toml")]
        rules: PathBuf,
    },
    /// Ranger les mails de la boîte de réception dans des dossiers
    Sort {
        #[arg(long, default_value_t = 100)]
        limit: usize,
        #[arg(long, default_value = "rules.toml")]
        rules: PathBuf,
        /// Montrer ce qui serait fait, sans rien modifier
        #[arg(long)]
        dry_run: bool,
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
        Command::Senders { limit, top, rules } => {
            senders(&store, &user, limit, top, &rules).await?
        }
        Command::Sort {
            limit,
            rules,
            dry_run,
        } => sort(&store, &user, limit, &rules, dry_run).await?,
    }
    Ok(())
}

async fn list(store: &FileTokenStore, user: &UserId, limit: usize, rules: &Path) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user).await?;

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

async fn senders(
    store: &FileTokenStore,
    user: &UserId,
    limit: usize,
    top: usize,
    rules: &Path,
) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user).await?;

    let senders = application::top_senders(&mailbox, &rules, limit).await?;
    for sender in senders.into_iter().take(top) {
        let category = sender
            .category
            .map_or_else(|| "?".to_owned(), |category| category.0);
        println!(
            "{:>5}  {}  [{category}]",
            sender.count,
            printable(&sender.sender)
        );
    }
    Ok(())
}

async fn sort(
    store: &FileTokenStore,
    user: &UserId,
    limit: usize,
    rules: &Path,
    dry_run: bool,
) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user).await?;
    let plan = application::plan_sort(&mailbox, &mailbox, &rules, limit).await?;

    print_plan(&plan, dry_run);
    if dry_run {
        println!("\nSimulation : rien n'a été modifié.");
        return Ok(());
    }

    let report = application::apply_sort(&mailbox, plan).await;
    println!("\n{} mails déplacés.", report.moved);
    if let Some(error) = report.errors.first() {
        anyhow::bail!("{} échecs, le premier : {error}", report.errors.len());
    }
    Ok(())
}

fn print_plan(plan: &SortPlan, detailed: bool) {
    if !plan.folders_to_create.is_empty() {
        println!("Dossiers à créer : {}", plan.folders_to_create.join(", "));
    }
    for group in &plan.groups {
        let name = match &group.destination {
            Destination::Junk => "Courrier indésirable",
            Destination::Folder(name) => name,
        };
        println!("\n{name} : {} mails", group.emails.len());
        if detailed {
            for email in &group.emails {
                println!(
                    "  {} : {}",
                    printable(&email.sender),
                    printable(&email.subject)
                );
            }
        }
    }
    println!("\nSans règle, laissés en place : {}", plan.unmatched);
}

async fn mailbox(store: &FileTokenStore, user: &UserId) -> Result<OutlookMailbox> {
    let token =
        application::access_token(&authenticator()?, store, user, Provider::Outlook).await?;
    Ok(OutlookMailbox::new(token))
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
