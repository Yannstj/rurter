mod app;
mod view;

use std::path::Path;

use anyhow::Result;
use application::{Account, UserId};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use token_file::FileTokenStore;

use crate::{mailbox, rules};
use app::App;

pub async fn run(
    store: &FileTokenStore,
    user: &UserId,
    account: &Account,
    limit: usize,
    rules: &Path,
) -> Result<()> {
    let rules = rules::load(rules)?;
    let mailbox = mailbox(store, user, account).await?;
    // Tout est lu avant d'ouvrir l'écran : la progression s'affiche normalement.
    let plan = application::plan_sort(&mailbox, &mailbox, &rules, limit).await?;

    // `init` prend tout le terminal, `restore` le rend, même si la boucle échoue.
    let mut terminal = ratatui::try_init()?;
    let result = browse(&mut terminal, App::new(account.name(), plan));
    ratatui::restore();
    result
}

/// Redessine tout l'écran, puis attend une touche.
fn browse(terminal: &mut DefaultTerminal, mut app: App) -> Result<()> {
    loop {
        terminal.draw(|frame| view::draw(frame, &mut app))?;

        if let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            // L'écran capte le clavier : Ctrl+C n'arrête plus le programme tout seul.
            let interrupted =
                key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
            if interrupted || !app.handle(key.code) {
                return Ok(());
            }
        }
    }
}
