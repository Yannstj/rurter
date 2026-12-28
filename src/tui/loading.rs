use std::path::Path;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Result, bail};
use application::{Account, Progress, Step, UserId};
use domain::RuleSet;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, KeyCode};
use token_file::FileTokenStore;
use tokio::time::interval;

use super::app::App;
use super::{next_key, view};
use crate::{mailbox_reporting, rules, rules_path};

const REFRESH: Duration = Duration::from_millis(100);

pub enum Loaded {
    Ready(Box<App>),
    Back,
    Quit,
}

/// Retient le dernier avancement, que l'écran vient lire.
/// Les `Atomic` se modifient sans `&mut`, ce qu'impose le port `Progress`.
#[derive(Default)]
pub struct ScreenProgress {
    done: AtomicUsize,
    total: AtomicUsize,
}

impl Progress for ScreenProgress {
    fn advance(&self, _: Step, done: usize, total: usize) {
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }
}

pub async fn load(
    terminal: &mut DefaultTerminal,
    store: &FileTokenStore,
    user: &UserId,
    account: &Account,
    label: &str,
    limit: usize,
    chosen_rules: Option<&Path>,
) -> Result<Loaded> {
    let path = rules_path(chosen_rules.map(Path::to_owned), account)?;
    // Testé ici : l'avertissement de `rules::load` abîmerait l'écran.
    let missing = !path.exists();
    let rules = if missing {
        RuleSet::default()
    } else {
        rules::load(&path)?
    };

    let progress = Arc::new(ScreenProgress::default());
    let reading = async {
        let mailbox = mailbox_reporting(store, user, account, progress.clone()).await?;
        anyhow::Ok(application::plan_sort(&mailbox, &mailbox, &rules, limit).await?)
    };
    let title = format!("{label} : lecture des mails");

    Ok(
        match watch(terminal, &title, &progress, true, reading).await? {
            Outcome::Done(plan) => {
                let mut name = label.to_owned();
                if missing {
                    name.push_str(" (sans règles)");
                }
                Loaded::Ready(Box::new(App::new(&name, plan?)))
            }
            Outcome::Back => Loaded::Back,
            Outcome::Quit => Loaded::Quit,
        },
    )
}

/// Attend une tâche qui modifie la boîte : elle ne s'interrompt pas en route, pour que
/// l'historique reste juste.
pub async fn finish<T>(
    terminal: &mut DefaultTerminal,
    title: &str,
    progress: &ScreenProgress,
    task: impl Future<Output = T>,
) -> Result<T> {
    match watch(terminal, title, progress, false, task).await? {
        Outcome::Done(output) => Ok(output),
        Outcome::Back | Outcome::Quit => bail!("tâche interrompue"),
    }
}

enum Outcome<T> {
    Done(T),
    Back,
    Quit,
}

/// Fait avancer la tâche tout en redessinant la barre.
async fn watch<T>(
    terminal: &mut DefaultTerminal,
    title: &str,
    progress: &ScreenProgress,
    cancellable: bool,
    task: impl Future<Output = T>,
) -> Result<Outcome<T>> {
    // Une tâche `async` ne fait rien tant qu'on ne l'attend pas : `select!` la fait avancer.
    let mut task = pin!(task);
    let mut refresh = interval(REFRESH);

    loop {
        tokio::select! {
            output = &mut task => return Ok(Outcome::Done(output)),
            _ = refresh.tick() => {
                let done = progress.done.load(Ordering::Relaxed);
                let total = progress.total.load(Ordering::Relaxed);
                terminal.draw(|frame| view::loading(frame, title, done, total, cancellable))?;
                // `poll` sans délai : on ne bloque pas la tâche pour attendre une touche.
                while event::poll(Duration::ZERO)? {
                    // Lue même si elle ne sert à rien, pour ne pas agir après coup.
                    match next_key()? {
                        Some(KeyCode::Esc) if cancellable => return Ok(Outcome::Back),
                        Some(KeyCode::Char('q') | KeyCode::Null) if cancellable => {
                            return Ok(Outcome::Quit);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
