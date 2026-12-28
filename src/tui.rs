mod app;
mod labels;
mod loading;
mod view;

use std::path::{Path, PathBuf};

use anyhow::Result;
use application::{Account, UserId};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::widgets::ListState;
use token_file::FileTokenStore;

use crate::personal_file;
use app::{Action, App};
use labels::Labels;
use loading::Loaded;

/// Sans compte désigné, commence par l'accueil.
pub async fn run(
    store: &FileTokenStore,
    user: &UserId,
    opened: Option<Account>,
    limit: usize,
    rules: Option<PathBuf>,
) -> Result<()> {
    // `init` prend tout le terminal, `restore` le rend, même si la navigation échoue.
    let mut terminal = ratatui::try_init()?;
    let result = navigate(&mut terminal, store, user, opened, limit, rules.as_deref()).await;
    ratatui::restore();
    result
}

/// Accueil, chargement, dossiers, puis retour à l'accueil.
async fn navigate(
    terminal: &mut DefaultTerminal,
    store: &FileTokenStore,
    user: &UserId,
    mut opened: Option<Account>,
    limit: usize,
    rules: Option<&Path>,
) -> Result<()> {
    let mut accounts = store.accounts(user)?;
    // Les Gmail ensemble, puis les Outlook. Ce tri garde l'ordre des noms dans chaque groupe.
    accounts.sort_by_key(|account| account.provider().name());
    let labels = Labels::load(&personal_file("labels.toml")?)?;
    let mut cursor = ListState::default().with_selected(Some(0));
    let mut failure = None;

    loop {
        let account = match opened.take() {
            Some(account) => account,
            None => match home(
                terminal,
                &accounts,
                &labels,
                &mut cursor,
                failure.as_deref(),
            )? {
                Some(account) => account,
                None => return Ok(()),
            },
        };
        failure = None;

        let label = labels.of(&account);
        match loading::load(terminal, store, user, &account, &label, limit, rules).await {
            Ok(Loaded::Ready(app)) => {
                if browse(terminal, app)? == Action::Quit {
                    return Ok(());
                }
            }
            Ok(Loaded::Back) => {}
            Ok(Loaded::Quit) => return Ok(()),
            // Affichée sur l'accueil : une boîte en panne n'empêche pas d'en ouvrir une autre.
            Err(error) => failure = Some(format!("{label} : {error:#}")),
        }
    }
}

/// Le compte choisi, ou `None` pour quitter.
fn home(
    terminal: &mut DefaultTerminal,
    accounts: &[Account],
    labels: &Labels,
    cursor: &mut ListState,
    failure: Option<&str>,
) -> Result<Option<Account>> {
    loop {
        terminal.draw(|frame| view::home(frame, accounts, labels, cursor, failure))?;
        match next_key()? {
            Some(KeyCode::Char('q') | KeyCode::Esc) => return Ok(None),
            Some(KeyCode::Up | KeyCode::Char('k')) => cursor.select_previous(),
            Some(KeyCode::Down | KeyCode::Char('j')) => cursor.select_next(),
            Some(KeyCode::Enter) => {
                if let Some(account) = cursor.selected().and_then(|index| accounts.get(index)) {
                    return Ok(Some(account.clone()));
                }
            }
            _ => {}
        }
    }
}

/// Redessine tout l'écran, puis attend une touche.
fn browse(terminal: &mut DefaultTerminal, mut app: App) -> Result<Action> {
    loop {
        terminal.draw(|frame| view::folders(frame, &mut app))?;
        if let Some(key) = next_key()? {
            let action = app.handle(key);
            if action != Action::Stay {
                return Ok(action);
            }
        }
    }
}

/// La touche enfoncée, ou `None` pour un autre événement (fenêtre redimensionnée…).
fn next_key() -> Result<Option<KeyCode>> {
    let Event::Key(key) = event::read()? else {
        return Ok(None);
    };
    if key.kind != KeyEventKind::Press {
        return Ok(None);
    }
    // L'écran capte le clavier : Ctrl+C n'arrête plus le programme tout seul.
    let interrupted =
        key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
    Ok(Some(if interrupted {
        KeyCode::Char('q')
    } else {
        key.code
    }))
}
