use std::path::Path;
use std::pin::pin;
use std::time::{Duration, SystemTime};

use anyhow::{Result, bail};
use application::{AccessError, Account, SortReport, UserId};
use chrono::Local;
use token_file::FileTokenStore;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::{MissedTickBehavior, interval};

use crate::progress::TerminalProgress;
use crate::{decision_store, mailbox, rules, rules_path};

const CHECK_EVERY: Duration = Duration::from_secs(60);
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(15 * 60);

/// Ce que `watch` trie à chaque passage.
// `'a` : on prête le compte et le chemin, `Scope` ne peut pas vivre plus longtemps qu'eux.
#[derive(Clone, Copy)]
pub enum Scope<'a> {
    One {
        account: &'a Account,
        rules: &'a Path,
    },
    /// Tous les comptes connectés qui ont un fichier de règles.
    All,
}

pub async fn run(
    store: &FileTokenStore,
    user: &UserId,
    scope: Scope<'_>,
    period: Duration,
    limit: usize,
) -> Result<()> {
    // `docker stop` envoie SIGTERM, le clavier envoie Ctrl+C.
    let mut terminate = signal(SignalKind::terminate())?;
    // `pin!` : le même futur est réutilisé à chaque tour, il ne doit plus bouger en mémoire.
    let mut shutdown = pin!(async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    });

    // Le minuteur de tokio s'arrête pendant la veille du Mac : on compare donc à l'horloge,
    // régulièrement, pour savoir si le prochain tri est dû.
    let mut ticker = interval(CHECK_EVERY.min(period));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut due = SystemTime::now();
    println!("Tri toutes les {}. Ctrl+C pour arrêter.", readable(period));

    loop {
        // L'arrêt n'est regardé qu'entre deux tris : un déplacement n'est jamais coupé en route.
        tokio::select! {
            biased;
            () = &mut shutdown => break,
            _ = ticker.tick() => {}
        }
        if SystemTime::now() < due {
            continue;
        }

        let time = Local::now().format("%d/%m/%Y %H:%M").to_string();
        let complete = match scope {
            Scope::One { account, rules } => {
                match sort_once(store, user, account, limit, rules).await {
                    Ok(report) => {
                        println!("{time}  {}", summary(&report));
                        true
                    }
                    Err(error) if is_session_lost(&error) => return Err(error),
                    Err(error) => {
                        eprintln!("{time}  tri impossible : {error:#}");
                        false
                    }
                }
            }
            Scope::All => sort_all(store, user, limit, &time).await?,
        };
        let delay = if complete {
            period
        } else {
            period.min(RETRY_AFTER_FAILURE)
        };
        due = SystemTime::now() + delay;
    }
    println!("Arrêt.");
    Ok(())
}

fn readable(period: Duration) -> String {
    let minutes = period.as_secs() / 60;
    if minutes.is_multiple_of(60) {
        format!("{} h", minutes / 60)
    } else {
        format!("{minutes} min")
    }
}

/// `false` : un compte a échoué, il faudra réessayer sans attendre le prochain tri.
async fn sort_all(store: &FileTokenStore, user: &UserId, limit: usize, time: &str) -> Result<bool> {
    // Relus à chaque passage : un compte connecté entre-temps est pris sans redémarrer.
    let accounts = store.accounts(user)?;
    for error in &accounts.unreadable {
        eprintln!("{time}  {error}");
    }
    if accounts.connected.is_empty() {
        bail!("aucun compte connecté, utilise d'abord `login`");
    }

    let mut complete = true;
    for account in &accounts.connected {
        let name = account.name();
        let rules = rules_path(None, account)?;
        if !rules.exists() {
            println!("{time}  {name} : pas de règles, ignoré");
            continue;
        }
        match sort_once(store, user, account, limit, &rules).await {
            Ok(report) => println!("{time}  {name} : {}", summary(&report)),
            // Réessayer n'y changerait rien, et les autres comptes continuent.
            Err(error) if is_session_lost(&error) => eprintln!("{time}  {name} : {error:#}"),
            Err(error) => {
                eprintln!("{time}  {name} : tri impossible : {error:#}");
                complete = false;
            }
        }
    }
    Ok(complete)
}

async fn sort_once(
    store: &FileTokenStore,
    user: &UserId,
    account: &Account,
    limit: usize,
    rules: &Path,
) -> Result<SortReport> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user, account).await?;
    let plan = application::plan_sort(&mailbox, &mailbox, &rules, limit).await?;
    let decisions = decision_store()?;
    Ok(application::apply_sort(&mailbox, &decisions, user, account, plan, &TerminalProgress).await)
}

fn is_session_lost(error: &anyhow::Error) -> bool {
    // `downcast_ref` retrouve le type d'origine caché dans une erreur `anyhow`.
    matches!(error.downcast_ref(), Some(AccessError::NotLoggedIn))
}

fn summary(report: &SortReport) -> String {
    let moved = format!("{} mails rangés", report.moved);
    match report.errors.first() {
        Some(error) => format!(
            "{moved}, {} échecs, le premier : {error}",
            report.errors.len()
        ),
        None => moved,
    }
}
