mod mail;
mod progress;
mod rules;
mod tui;
mod watch;

use std::collections::BTreeMap;
use std::env;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use application::{
    Account, AccountName, Decision, DecisionStore, Destination, ListedEmail, Progress, Provider,
    SortPlan, TokenStore, UserId,
};
use chrono::{DateTime, Local};
use clap::{Parser, Subcommand, ValueEnum};
use gmail::GmailMailbox;
use mail::AnyMailbox;
use oauth::OAuthAuthenticator;
use outlook::OutlookMailbox;
use progress::TerminalProgress;
use store_sqlite::{SqliteDecisionStore, SqliteEmailCache};
use token_file::FileTokenStore;
use watch::Scope;

#[derive(Parser)]
#[command(about = "Trieur de mails")]
struct Cli {
    /// Fournisseur de la boîte (outlook par défaut)
    #[arg(long, global = true, value_enum)]
    mailbox: Option<Mailbox>,
    /// Nom du compte, pour en avoir plusieurs chez un même fournisseur
    #[arg(long, global = true)]
    account: Option<String>,
    /// Sans commande, l'interface plein écran s'ouvre
    #[command(subcommand)]
    command: Option<Command>,
}

/// Mails lus par l'interface quand `--limit` n'est pas précisé.
const TUI_LIMIT: usize = 1000;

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
        /// Par défaut : `rules-<compte>.toml` ici, dans `config/` ou dans le dossier de configuration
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
        /// Par défaut : `rules-<compte>.toml` ici, dans `config/` ou dans le dossier de configuration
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
    /// Effacer les mails gardés sur ce Mac pour ne pas les retélécharger
    Forget,
    /// Trier en continu, à intervalle régulier (Ctrl+C pour arrêter)
    Watch {
        /// Minutes entre deux tris
        #[arg(long, env = "RURTER_INTERVAL", default_value_t = 24 * 60, value_parser = clap::value_parser!(u64).range(1..))]
        interval: u64,
        #[arg(long, env = "RURTER_LIMIT", default_value_t = 500)]
        limit: usize,
        /// Par défaut : `rules-<compte>.toml` ici, dans `config/` ou dans le dossier de configuration
        #[arg(long)]
        rules: Option<PathBuf>,
        /// Trier tous les comptes connectés, chacun avec ses règles
        #[arg(long, conflicts_with = "rules")]
        all_accounts: bool,
    },
    /// Parcourir à l'écran ce que le tri ferait, puis trier ou annuler
    Tui {
        #[arg(long, default_value_t = TUI_LIMIT)]
        limit: usize,
        /// Par défaut : `rules-<compte>.toml` ici, dans `config/` ou dans le dossier de configuration
        #[arg(long)]
        rules: Option<PathBuf>,
    },
    /// Ranger les mails de la boîte de réception dans des dossiers
    Sort {
        #[arg(long, default_value_t = 100)]
        limit: usize,
        /// Par défaut : `rules-<compte>.toml` ici, dans `config/` ou dans le dossier de configuration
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
    let explicit = cli.account.is_some() || cli.mailbox.is_some();
    let account = resolve_account(&store, &user, cli.account, cli.mailbox)?;
    let rules_for = |chosen| rules_path(chosen, &account);
    // L'interface n'ouvre directement une boîte que si on l'a désignée.
    let opened = explicit.then(|| account.clone());

    let Some(command) = cli.command else {
        return tui::run(&store, &user, opened, TUI_LIMIT, None).await;
    };
    match command {
        Command::Login { port, bind } => {
            let authenticator =
                authenticator(account.provider())?.listen_on(SocketAddr::new(bind, port));
            application::login(&authenticator, &store, &user, &account).await?;
            println!(
                "Connexion enregistrée pour le compte « {} ».",
                account.name()
            );
            print_address(&store, &user, &account).await;
        }
        Command::List { limit, rules } => {
            list(&store, &user, &account, limit, &rules_for(rules)?).await?
        }
        Command::Senders { limit, top, rules } => {
            senders(&store, &user, &account, limit, top, &rules_for(rules)?).await?
        }
        Command::Forget => {
            let count = email_cache(&user, &account)?.clear()?;
            println!(
                "{count} mails oubliés pour le compte « {} ».",
                account.name()
            );
        }
        Command::History { limit } => history(&user, &account, limit)?,
        Command::Undo { dry_run } => undo(&store, &user, &account, dry_run).await?,
        Command::Tui { limit, rules } => tui::run(&store, &user, opened, limit, rules).await?,
        Command::Sort {
            limit,
            rules,
            dry_run,
        } => sort(&store, &user, &account, limit, &rules_for(rules)?, dry_run).await?,
        Command::Watch {
            interval,
            limit,
            rules,
            all_accounts,
        } => {
            let minutes = Duration::from_secs(interval * 60);
            if all_accounts {
                anyhow::ensure!(
                    !explicit,
                    "--all-accounts ne va pas avec --account ni --mailbox"
                );
                watch::run(&store, &user, Scope::All, minutes, limit).await?
            } else {
                let rules = rules_for(rules)?;
                let scope = Scope::One {
                    account: &account,
                    rules: &rules,
                };
                watch::run(&store, &user, scope, minutes, limit).await?
            }
        }
    }
    Ok(())
}

async fn list(
    store: &FileTokenStore,
    user: &UserId,
    account: &Account,
    limit: usize,
    rules: &Path,
) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user, account).await?;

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
    account: &Account,
    limit: usize,
    top: usize,
    rules: &Path,
) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user, account).await?;

    let senders = application::top_senders(&mailbox, &rules, limit).await?;
    for sender in senders.into_iter().take(top) {
        let category = sender
            .category
            .map_or_else(|| "?".to_owned(), |category| category.0);
        println!(
            "{:>5}  {}  « {} »  [{category}]",
            sender.count,
            printable(&sender.sender),
            printable(&sender.sender_name)
        );
    }
    Ok(())
}

async fn sort(
    store: &FileTokenStore,
    user: &UserId,
    account: &Account,
    limit: usize,
    rules: &Path,
    dry_run: bool,
) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user, account).await?;
    let plan = application::plan_sort(&mailbox, &mailbox, &rules, limit).await?;

    print_plan(&plan, dry_run);
    if dry_run {
        println!("\nSimulation : rien n'a été modifié.");
        return Ok(());
    }

    // Ouverte avant de déplacer : si la base est inutilisable, rien n'est touché.
    let decisions = decision_store()?;
    let report =
        application::apply_sort(&mailbox, &decisions, user, account, plan, &TerminalProgress).await;
    println!("\n{} mails déplacés.", report.moved);
    if let Some(error) = report.errors.first() {
        anyhow::bail!("{} échecs, le premier : {error}", report.errors.len());
    }
    Ok(())
}

fn history(user: &UserId, account: &Account, limit: usize) -> Result<()> {
    for Decision {
        sender,
        subject,
        destination,
        decided_at,
        undone,
        ..
    } in decision_store()?.history(user, account, limit)?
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
    account: &Account,
    dry_run: bool,
) -> Result<()> {
    let decisions = decision_store()?;

    if dry_run {
        for decision in decisions.last_run(user, account)? {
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

    let mailbox = mailbox(store, user, account).await?;
    let report =
        application::undo_last_sort(&mailbox, &decisions, user, account, &TerminalProgress).await?;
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

fn email_cache(user: &UserId, account: &Account) -> Result<SqliteEmailCache> {
    let path = data_dir()?.join("rurter.db");
    Ok(SqliteEmailCache::open(&path, user, account)?)
}

fn decision_store() -> Result<SqliteDecisionStore> {
    Ok(SqliteDecisionStore::open(&data_dir()?.join("rurter.db"))?)
}

fn print_plan(plan: &SortPlan, detailed: bool) {
    if !plan.folders_to_create.is_empty() {
        println!("Dossiers à créer : {}", plan.folders_to_create.join(", "));
    }
    for group in &plan.groups {
        println!(
            "\n{} : {} mails",
            destination_name(&group.destination),
            group.emails.len()
        );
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
    if detailed {
        print_summary(plan);
    }
    println!("\nSans règle, laissés en place : {}", plan.unmatched.len());
}

/// Sous le détail, qui peut faire des milliers de lignes : les expéditeurs de chaque dossier.
fn print_summary(plan: &SortPlan) {
    println!("\n=== Résumé ===");
    for group in &plan.groups {
        println!(
            "{} : {} mails",
            destination_name(&group.destination),
            group.emails.len()
        );
        let mut senders: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for email in &group.emails {
            *senders
                .entry((&email.sender_name, &email.sender))
                .or_default() += 1;
        }
        for ((name, address), count) in senders {
            println!("    {count}  {} <{}>", printable(name), printable(address));
        }
    }
}

fn destination_name(destination: &Destination) -> &str {
    match destination {
        Destination::Junk => "Courrier indésirable",
        Destination::Folder(name) => name,
    }
}

async fn mailbox(store: &FileTokenStore, user: &UserId, account: &Account) -> Result<AnyMailbox> {
    mailbox_reporting(store, user, account, Arc::new(TerminalProgress)).await
}

async fn mailbox_reporting(
    store: &FileTokenStore,
    user: &UserId,
    account: &Account,
    progress: Arc<dyn Progress>,
) -> Result<AnyMailbox> {
    let provider = account.provider();
    let token = application::access_token(&authenticator(provider)?, store, user, account).await?;
    Ok(match provider {
        Provider::Outlook => AnyMailbox::Outlook(OutlookMailbox::new(token).reporting(progress)),
        Provider::Gmail => AnyMailbox::Gmail(
            GmailMailbox::new(token)
                .reporting(progress)
                .caching(Arc::new(email_cache(user, account)?)),
        ),
    })
}

/// Sans `--account`, le compte porte le nom de son fournisseur.
fn resolve_account(
    store: &FileTokenStore,
    user: &UserId,
    name: Option<String>,
    mailbox: Option<Mailbox>,
) -> Result<Account> {
    let chosen = mailbox.map(Provider::from);
    let Some(name) = name else {
        return Ok(Account::default_for(chosen.unwrap_or(Provider::Outlook)));
    };
    let name = AccountName::new(&name)?;
    let provider = match (store.provider_of(user, &name)?, chosen) {
        (Some(known), Some(chosen)) if known != chosen => anyhow::bail!(
            "le compte « {} » est un compte {}",
            name.as_str(),
            known.name()
        ),
        (Some(known), _) => known,
        (None, Some(chosen)) => chosen,
        (None, None) => anyhow::bail!(
            "compte « {} » inconnu : connecte-le avec `login` et --mailbox outlook|gmail",
            name.as_str()
        ),
    };
    Ok(Account::new(name, provider)?)
}

/// Permet de vérifier qu'on a connecté la bonne boîte. Gmail seulement : avec Outlook, il
/// faudrait demander une permission de plus.
async fn print_address(store: &FileTokenStore, user: &UserId, account: &Account) {
    if let Ok(AnyMailbox::Gmail(mailbox)) = mailbox(store, user, account).await
        && let Ok(address) = mailbox.address().await
    {
        println!("Adresse connectée : {}", printable(&address));
    }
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

fn rules_path(chosen: Option<PathBuf>, account: &Account) -> Result<PathBuf> {
    if let Some(path) = chosen {
        return Ok(path);
    }
    personal_file(&format!("rules-{}.toml", account.name()))
}

/// Un fichier de réglages : ici, dans `config/`, ou sinon dans le dossier de configuration.
fn personal_file(name: &str) -> Result<PathBuf> {
    // `config/` est le dossier partagé avec le conteneur Docker.
    for local in [PathBuf::from(name), Path::new("config").join(name)] {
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
