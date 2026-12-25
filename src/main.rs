mod mail;
mod progress;
mod rules;
mod watch;

use std::env;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use application::{Decision, DecisionStore, Destination, ListedEmail, Provider, SortPlan, UserId};
use chrono::{DateTime, Local};
use clap::{Parser, Subcommand, ValueEnum};
use gmail::GmailMailbox;
use mail::AnyMailbox;
use oauth::OAuthAuthenticator;
use outlook::OutlookMailbox;
use progress::TerminalProgress;
use store_sqlite::SqliteDecisionStore;
use token_file::FileTokenStore;

#[derive(Parser)]
#[command(about = "Trieur de mails")]
struct Cli {
    /// Boîte concernée
    #[arg(long, global = true, value_enum, default_value_t = Mailbox::Outlook)]
    mailbox: Mailbox,
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum Mailbox {
    Outlook,
    Gmail,
}

impl From<Mailbox> for Provider {
    fn from(mailbox: Mailbox) -> Self {
        match mailbox {
            Mailbox::Outlook => Provider::Outlook,
            Mailbox::Gmail => Provider::Gmail,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// Se connecter à sa boîte mail
    Login {
        /// Port local qui reçoit le retour du navigateur (0 : au choix du système)
        #[arg(long, env = "RURTER_LOGIN_PORT", default_value_t = 0)]
        port: u16,
        /// Interface d'écoute de ce port
        #[arg(long, env = "RURTER_LOGIN_BIND", default_value = "127.0.0.1")]
        bind: IpAddr,
    },
    /// Afficher les derniers mails et leur catégorie, sans rien modifier
    List {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Par défaut : `rules-<boîte>.toml` ici, dans `config/` ou dans le dossier de configuration
        #[arg(long)]
        rules: Option<PathBuf>,
    },
    /// Afficher les expéditeurs les plus fréquents, pour écrire les règles
    Senders {
        /// Nombre de mails analysés
        #[arg(long, default_value_t = 500)]
        limit: usize,
        /// Nombre d'expéditeurs affichés
        #[arg(long, default_value_t = 30)]
        top: usize,
        /// Par défaut : `rules-<boîte>.toml` ici, dans `config/` ou dans le dossier de configuration
        #[arg(long)]
        rules: Option<PathBuf>,
    },
    /// Afficher les derniers mails déplacés
    History {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Remettre dans la boîte de réception les mails du dernier tri
    Undo {
        /// Montrer les mails concernés, sans rien modifier
        #[arg(long)]
        dry_run: bool,
    },
    /// Trier en continu, à intervalle régulier (Ctrl+C pour arrêter)
    Watch {
        /// Minutes entre deux tris
        #[arg(long, env = "RURTER_INTERVAL", default_value_t = 24 * 60, value_parser = clap::value_parser!(u64).range(1..))]
        interval: u64,
        #[arg(long, env = "RURTER_LIMIT", default_value_t = 500)]
        limit: usize,
        /// Par défaut : `rules-<boîte>.toml` ici, dans `config/` ou dans le dossier de configuration
        #[arg(long)]
        rules: Option<PathBuf>,
    },
    /// Ranger les mails de la boîte de réception dans des dossiers
    Sort {
        #[arg(long, default_value_t = 100)]
        limit: usize,
        /// Par défaut : `rules-<boîte>.toml` ici, dans `config/` ou dans le dossier de configuration
        #[arg(long)]
        rules: Option<PathBuf>,
        /// Montrer ce qui serait fait, sans rien modifier
        #[arg(long)]
        dry_run: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    // Le fichier `.env` est facultatif. Lu avant les options, qui peuvent venir de ses variables.
    let _ = dotenvy::dotenv();
    let cli = Cli::parse();

    let store = FileTokenStore::new(data_dir()?);
    let user = UserId::local();
    let provider = Provider::from(cli.mailbox);
    let rules_for = |chosen| rules_path(chosen, provider);

    match cli.command {
        Command::Login { port, bind } => {
            let authenticator = authenticator(provider)?.listen_on(SocketAddr::new(bind, port));
            application::login(&authenticator, &store, &user, provider).await?;
            println!("Connexion enregistrée.");
        }
        Command::List { limit, rules } => {
            list(&store, &user, provider, limit, &rules_for(rules)?).await?
        }
        Command::Senders { limit, top, rules } => {
            senders(&store, &user, provider, limit, top, &rules_for(rules)?).await?
        }
        Command::History { limit } => history(&user, provider, limit)?,
        Command::Undo { dry_run } => undo(&store, &user, provider, dry_run).await?,
        Command::Sort {
            limit,
            rules,
            dry_run,
        } => sort(&store, &user, provider, limit, &rules_for(rules)?, dry_run).await?,
        Command::Watch {
            interval,
            limit,
            rules,
        } => {
            let minutes = Duration::from_secs(interval * 60);
            let rules = rules_for(rules)?;
            watch::run(&store, &user, provider, minutes, limit, &rules).await?
        }
    }
    Ok(())
}

async fn list(
    store: &FileTokenStore,
    user: &UserId,
    provider: Provider,
    limit: usize,
    rules: &Path,
) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user, provider).await?;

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
    provider: Provider,
    limit: usize,
    top: usize,
    rules: &Path,
) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user, provider).await?;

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
    provider: Provider,
    limit: usize,
    rules: &Path,
    dry_run: bool,
) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user, provider).await?;
    let plan = application::plan_sort(&mailbox, &mailbox, &rules, limit).await?;

    print_plan(&plan, dry_run);
    if dry_run {
        println!("\nSimulation : rien n'a été modifié.");
        return Ok(());
    }

    // Ouverte avant de déplacer : si la base est inutilisable, rien n'est touché.
    let decisions = decision_store()?;
    let report = application::apply_sort(
        &mailbox,
        &decisions,
        user,
        provider,
        plan,
        &TerminalProgress,
    )
    .await;
    println!("\n{} mails déplacés.", report.moved);
    if let Some(error) = report.errors.first() {
        anyhow::bail!("{} échecs, le premier : {error}", report.errors.len());
    }
    Ok(())
}

fn history(user: &UserId, provider: Provider, limit: usize) -> Result<()> {
    for Decision {
        sender,
        subject,
        destination,
        decided_at,
        undone,
        ..
    } in decision_store()?.history(user, provider, limit)?
    {
        let status = if undone { " (annulé)" } else { "" };
        println!(
            "{}  [{destination}]{status} {} : {}",
            DateTime::<Local>::from(decided_at).format("%d/%m/%Y %H:%M"),
            printable(&sender),
            printable(&subject)
        );
    }
    Ok(())
}

async fn undo(
    store: &FileTokenStore,
    user: &UserId,
    provider: Provider,
    dry_run: bool,
) -> Result<()> {
    let decisions = decision_store()?;

    if dry_run {
        for decision in decisions.last_run(user, provider)? {
            println!(
                "[{}] {} : {}",
                decision.destination,
                printable(&decision.sender),
                printable(&decision.subject)
            );
        }
        println!("\nSimulation : rien n'a été modifié.");
        return Ok(());
    }

    let mailbox = mailbox(store, user, provider).await?;
    let report =
        application::undo_last_sort(&mailbox, &decisions, user, provider, &TerminalProgress)
            .await?;
    println!(
        "{} mails remis dans la boîte de réception.",
        report.restored
    );
    if report.gone > 0 {
        println!("{} mails n'existent plus.", report.gone);
    }
    if let Some(error) = report.errors.first() {
        anyhow::bail!("{} échecs, le premier : {error}", report.errors.len());
    }
    Ok(())
}

fn decision_store() -> Result<SqliteDecisionStore> {
    Ok(SqliteDecisionStore::open(&data_dir()?.join("rurter.db"))?)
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

async fn mailbox(store: &FileTokenStore, user: &UserId, provider: Provider) -> Result<AnyMailbox> {
    let token = application::access_token(&authenticator(provider)?, store, user, provider).await?;
    let progress = Arc::new(TerminalProgress);
    Ok(match provider {
        Provider::Outlook => AnyMailbox::Outlook(OutlookMailbox::new(token).reporting(progress)),
        Provider::Gmail => AnyMailbox::Gmail(GmailMailbox::new(token).reporting(progress)),
    })
}

/// Un objet de mail vient de l'extérieur : sans ce filtre, il pourrait piloter le terminal.
fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn authenticator(provider: Provider) -> Result<OAuthAuthenticator> {
    let required = |name: &str| {
        env::var(name)
            .with_context(|| format!("{name} manquant (variable d'environnement ou fichier .env)"))
    };
    Ok(match provider {
        Provider::Outlook => OAuthAuthenticator::outlook(required("AZURE_CLIENT_ID")?),
        Provider::Gmail => OAuthAuthenticator::gmail(
            required("GOOGLE_CLIENT_ID")?,
            env::var("GOOGLE_CLIENT_SECRET").ok(),
        ),
    })
}

fn rules_path(chosen: Option<PathBuf>, provider: Provider) -> Result<PathBuf> {
    if let Some(path) = chosen {
        return Ok(path);
    }
    let name = format!("rules-{}.toml", provider.name());
    // `config/` est le dossier partagé avec le conteneur Docker.
    for local in [PathBuf::from(&name), Path::new("config").join(&name)] {
        if local.exists() {
            return Ok(local);
        }
    }
    Ok(data_dir()?.join(name))
}

fn data_dir() -> Result<PathBuf> {
    if let Some(directory) = env::var_os("RURTER_DATA_DIR") {
        return Ok(directory.into());
    }
    let config = dirs::config_dir().context("dossier de configuration introuvable")?;
    Ok(config.join("rurter"))
}
