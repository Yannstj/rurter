use std::path::Path;
use std::pin::pin;
use std::time::{Duration, SystemTime};

use anyhow::Result;
use application::{AccessError, Provider, SortReport, UserId};
use chrono::Local;
use token_file::FileTokenStore;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::{MissedTickBehavior, interval};

use crate::progress::TerminalProgress;
use crate::{decision_store, mailbox, rules};

const CHECK_EVERY: Duration = Duration::from_secs(60);
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(15 * 60);

pub async fn run(
    store: &FileTokenStore,
    user: &UserId,
    provider: Provider,
    period: Duration,
    limit: usize,
    rules: &Path,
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

        let time = Local::now().format("%d/%m/%Y %H:%M");
        let delay = match sort_once(store, user, provider, limit, rules).await {
            Ok(report) => {
                println!("{time}  {}", summary(&report));
                period
            }
            Err(error) if is_session_lost(&error) => return Err(error),
            Err(error) => {
                eprintln!("{time}  tri impossible : {error:#}");
                period.min(RETRY_AFTER_FAILURE)
            }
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

async fn sort_once(
    store: &FileTokenStore,
    user: &UserId,
    provider: Provider,
    limit: usize,
    rules: &Path,
) -> Result<SortReport> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user, provider).await?;
    let plan = application::plan_sort(&mailbox, &mailbox, &rules, limit).await?;
    let decisions = decision_store()?;
    Ok(application::apply_sort(
        &mailbox,
        &decisions,
        user,
        provider,
        plan,
        &TerminalProgress,
    )
    .await)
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
