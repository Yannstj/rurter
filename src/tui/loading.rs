use std::path::Path;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::Result;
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
    Ready(App),
    Back,
    Quit,
}

/// Retient le dernier avancement, que l'écran vient lire.
/// Les `Atomic` se modifient sans `&mut`, ce qu'impose le port `Progress`.
#[derive(Default)]
struct ScreenProgress {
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
    // Un bloc `async` ne fait rien tant qu'on ne l'attend pas : `select!` le fait avancer.
    let mut reading = pin!(async {
        let mailbox = mailbox_reporting(store, user, account, progress.clone()).await?;
        anyhow::Ok(application::plan_sort(&mailbox, &mailbox, &rules, limit).await?)
    });
    let mut refresh = interval(REFRESH);

    loop {
        tokio::select! {
            plan = &mut reading => {
                let mut title = label.to_owned();
                if missing {
                    title.push_str(" (sans règles)");
                }
                return Ok(Loaded::Ready(App::new(&title, plan?)));
            }
            _ = refresh.tick() => {
                let done = progress.done.load(Ordering::Relaxed);
                let total = progress.total.load(Ordering::Relaxed);
                terminal.draw(|frame| view::loading(frame, label, done, total))?;
                // `poll` sans délai : on ne bloque pas la lecture pour attendre une touche.
                while event::poll(Duration::ZERO)? {
                    match next_key()? {
                        Some(KeyCode::Esc) => return Ok(Loaded::Back),
                        Some(KeyCode::Char('q')) => return Ok(Loaded::Quit),
                        _ => {}
                    }
                }
            }
        }
    }
}
