//! Ce qui modifie la boîte. Un échec devient un message, sans quitter l'interface.

use std::sync::Arc;

use anyhow::Result;
use application::{Account, SortError, SortPlan, UserId};
use ratatui::DefaultTerminal;
use token_file::FileTokenStore;

use super::loading::{ScreenProgress, finish};
use crate::{decision_store, mailbox_reporting};

pub async fn sort(
    terminal: &mut DefaultTerminal,
    store: &FileTokenStore,
    user: &UserId,
    account: &Account,
    label: &str,
    plan: SortPlan,
) -> Result<String> {
    let progress = Arc::new(ScreenProgress::default());
    let task = async {
        // Ouverte avant de déplacer : si la base est inutilisable, rien n'est touché.
        let decisions = decision_store()?;
        let mailbox = mailbox_reporting(store, user, account, progress.clone()).await?;
        anyhow::Ok(
            application::apply_sort(&mailbox, &decisions, user, account, plan, progress.as_ref())
                .await,
        )
    };
    let title = format!("{label} : tri en cours");

    Ok(match finish(terminal, &title, &progress, task).await? {
        Ok(report) => {
            let message = format!("{} mails rangés. u pour annuler.", report.moved);
            with_errors(message, &report.errors)
        }
        Err(error) => format!("Tri impossible : {error:#}"),
    })
}

pub async fn undo(
    terminal: &mut DefaultTerminal,
    store: &FileTokenStore,
    user: &UserId,
    account: &Account,
    label: &str,
) -> Result<String> {
    let progress = Arc::new(ScreenProgress::default());
    let task = async {
        let decisions = decision_store()?;
        let mailbox = mailbox_reporting(store, user, account, progress.clone()).await?;
        let report =
            application::undo_last_sort(&mailbox, &decisions, user, account, progress.as_ref())
                .await?;
        anyhow::Ok(report)
    };
    let title = format!("{label} : annulation en cours");

    Ok(match finish(terminal, &title, &progress, task).await? {
        Ok(report) => {
            let message = format!(
                "{} mails remis dans la boîte de réception, {} disparus.",
                report.restored, report.gone
            );
            with_errors(message, &report.errors)
        }
        Err(error) => format!("Annulation impossible : {error:#}"),
    })
}

fn with_errors(message: String, errors: &[SortError]) -> String {
    match errors.first() {
        Some(first) => format!("{message} {} échecs, le premier : {first}", errors.len()),
        None => message,
    }
}
