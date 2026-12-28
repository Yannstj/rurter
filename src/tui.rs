mod actions;
mod app;
mod labels;
mod loading;
mod rule_form;
mod view;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};

use anyhow::Result;
use application::{Account, DecisionStore, UserId};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::widgets::ListState;
use token_file::FileTokenStore;

use crate::{decision_store, personal_file, rules as rules_file, rules_path};
use app::{Action, App};
use labels::Labels;
use loading::Loaded;
use rule_form::RuleEdit;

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
    opened: Option<Account>,
    limit: usize,
    rules: Option<&Path>,
) -> Result<()> {
    let found = store.accounts(user)?;
    let mut accounts = found.connected;
    // Les Gmail ensemble, puis les Outlook. Ce tri garde l'ordre des noms dans chaque groupe.
    accounts.sort_by_key(|account| account.provider().name());
    let labels = Labels::load(&personal_file("labels.toml")?)?;
    let mut cursor = ListState::default().with_selected(Some(0));
    // Affiché en rouge sur l'accueil.
    let errors: Vec<String> = found.unreadable.iter().map(ToString::to_string).collect();
    let mut failure = (!errors.is_empty()).then(|| errors.join(" · "));
    // Les boîtes déjà lues pendant cette session : y revenir est immédiat.
    let mut read: HashMap<usize, App> = HashMap::new();
    // Le résultat d'un tri, affiché une fois la boîte relue.
    let mut notice = None;
    let mut next = opened.and_then(|opened| accounts.iter().position(|a| *a == opened));
    // Demandé depuis l'accueil : ouvrir la boîte directement sur ses expéditeurs.
    let mut senders = false;
    // Par boîte à relire : les cases décochées et l'écran à retrouver.
    let mut resume = HashMap::new();

    loop {
        let index = match next.take() {
            Some(index) => index,
            None => match home(
                terminal,
                &accounts,
                &labels,
                &mut cursor,
                failure.as_deref(),
            )? {
                Some(choice) => {
                    senders = choice.senders;
                    choice.index
                }
                None => return Ok(()),
            },
        };
        failure = None;
        cursor.select(Some(index));

        let account = &accounts[index];
        let label = labels.of(account);
        // `Entry` : la case de cette boîte, à remplir seulement si elle est vide.
        if let Entry::Vacant(slot) = read.entry(index) {
            match loading::load(terminal, store, user, account, &label, limit, rules).await {
                Ok(Loaded::Ready(mut app)) => {
                    app.notice = notice.take();
                    // Retiré seulement ici : une lecture abandonnée ne perd pas les cases.
                    if let Some(resumed) = resume.remove(&index) {
                        app.restore(resumed);
                    }
                    slot.insert(*app);
                }
                Ok(Loaded::Back) => {
                    // Le résultat d'un tri, avec ses échecs, ne doit pas se perdre.
                    failure = notice.take().map(|notice| format!("{label} : {notice}"));
                    resume.values_mut().for_each(app::Resume::forget_screen);
                    continue;
                }
                Ok(Loaded::Quit) => return Ok(()),
                // Affichée sur l'accueil : une boîte en panne n'empêche pas d'en ouvrir une autre.
                Err(error) => {
                    failure = Some(match notice.take() {
                        Some(notice) => format!("{label} : {notice} · {error:#}"),
                        None => format!("{label} : {error:#}"),
                    });
                    resume.values_mut().for_each(app::Resume::forget_screen);
                    continue;
                }
            }
        }
        let Some(app) = read.get_mut(&index) else {
            continue;
        };

        // `take` rend la valeur et remet `false` : la demande ne sert qu'une fois.
        if std::mem::take(&mut senders) {
            app.open_senders(true);
        }

        let count = accounts.len();
        match browse(terminal, app, &accounts, &labels, index)? {
            Action::Quit => return Ok(()),
            Action::Next => next = Some((index + 1) % count),
            Action::Previous => next = Some((index + count - 1) % count),
            Action::Reload => {
                // Depuis les expéditeurs, on y revient, cases comprises. Depuis les dossiers,
                // relire repart de zéro.
                if let Some(app) = read.remove(&index)
                    && app.senders.is_some()
                {
                    resume.insert(index, app.into_resume(None));
                }
                next = Some(index);
            }
            Action::AskUndo => {
                match decision_store().and_then(|store| Ok(store.last_run(user, account)?)) {
                    Ok(run) => app.ask_undo(run.len()),
                    Err(error) => app.notice = Some(format!("{error:#}")),
                }
                next = Some(index);
            }
            Action::Sort => {
                // La boîte sort de la mémoire : elle sera relue après le tri.
                if let Some(app) = read.remove(&index) {
                    let plan = app.into_plan();
                    notice =
                        Some(actions::sort(terminal, store, user, account, &label, plan).await?);
                }
                next = Some(index);
            }
            Action::Undo => {
                notice = Some(actions::undo(terminal, store, user, account, &label).await?);
                read.remove(&index);
                next = Some(index);
            }
            Action::AskRule => {
                let found = writable_rules(rules, account).and_then(|path| {
                    let existing = match app.selected_email() {
                        Some(email) => rules_file::matching(&path, email)?,
                        None => None,
                    };
                    Ok((rules_file::categories(&path)?, existing))
                });
                match found {
                    Ok((folders, existing)) => app.open_rule_form(folders, existing),
                    Err(error) => app.notice = Some(format!("{error:#}")),
                }
                next = Some(index);
            }
            Action::WriteRule => {
                let Some(edit) = app.take_rule_edit() else {
                    continue;
                };
                match writable_rules(rules, account).and_then(|path| write_rule(&path, &edit)) {
                    // La boîte est relue pour que les mails changent de dossier.
                    Ok(done) => {
                        if let Some(app) = read.remove(&index) {
                            resume.insert(index, app.into_resume(Some(done)));
                        }
                        // Avec `--rules`, le fichier est partagé : les autres boîtes aussi
                        // sont à relire.
                        if rules.is_some() {
                            let others = read.drain();
                            resume.extend(others.map(|(i, app)| (i, app.into_resume(None))));
                        }
                    }
                    Err(error) => app.notice = Some(format!("{error:#}")),
                }
                next = Some(index);
            }
            Action::Back | Action::Stay => {}
        }
    }
}

/// Le fichier de règles à compléter. Un nouveau fichier va dans `config/` s'il existe :
/// Docker ne lit que ce dossier.
fn writable_rules(chosen: Option<&Path>, account: &Account) -> Result<PathBuf> {
    let path = rules_path(chosen.map(Path::to_owned), account)?;
    let config = Path::new("config");
    Ok(match path.file_name() {
        Some(name) if chosen.is_none() && !path.exists() && config.is_dir() => config.join(name),
        _ => path,
    })
}

/// Écrit la décision du formulaire, et rend le message à afficher.
fn write_rule(path: &Path, edit: &RuleEdit) -> Result<String> {
    let done = match edit {
        RuleEdit::Add { matcher, category } => {
            rules_file::append(path, matcher, category)?;
            "ajoutée"
        }
        RuleEdit::Move {
            index,
            matcher,
            category,
        } => {
            rules_file::change(path, *index, matcher, Some(category))?;
            "modifiée"
        }
        RuleEdit::Remove { index, matcher } => {
            rules_file::change(path, *index, matcher, None)?;
            "supprimée"
        }
    };
    Ok(format!("Règle {done} dans {}", path.display()))
}

/// La boîte choisie sur l'accueil, et ce qu'on veut y voir.
struct Choice {
    index: usize,
    senders: bool,
}

/// `None` pour quitter.
fn home(
    terminal: &mut DefaultTerminal,
    accounts: &[Account],
    labels: &Labels,
    cursor: &mut ListState,
    failure: Option<&str>,
) -> Result<Option<Choice>> {
    loop {
        terminal.draw(|frame| view::home(frame, accounts, labels, cursor, failure))?;
        match next_key()? {
            Some(KeyCode::Char('q') | KeyCode::Esc | KeyCode::Null) => return Ok(None),
            Some(KeyCode::Up | KeyCode::Char('k')) => cursor.select_previous(),
            Some(KeyCode::Down | KeyCode::Char('j')) => cursor.select_next(),
            Some(key @ (KeyCode::Enter | KeyCode::Char('e'))) => {
                if let Some(index) = cursor.selected().filter(|&index| index < accounts.len()) {
                    let senders = key == KeyCode::Char('e');
                    return Ok(Some(Choice { index, senders }));
                }
            }
            _ => {}
        }
    }
}

/// Redessine tout l'écran, puis attend une touche.
fn browse(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    accounts: &[Account],
    labels: &Labels,
    current: usize,
) -> Result<Action> {
    loop {
        terminal.draw(|frame| {
            if app.senders.is_some() {
                view::senders(frame, app, &labels.of(&accounts[current]));
            } else {
                view::folders(frame, app, accounts, labels, current);
            }
        })?;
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
    // Les autres raccourcis Ctrl sont ignorés, pour ne pas écrire leur lettre dans un champ.
    // Avec Alt en plus, c'est AltGr, qui sert à taper des caractères.
    let control =
        key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT);
    Ok(match key.code {
        KeyCode::Char('c') if control => Some(KeyCode::Null),
        KeyCode::Char(_) if control => None,
        code => Some(code),
    })
}
