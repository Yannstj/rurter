use application::SortPlan;
use domain::Email;
use ratatui::crossterm::event::KeyCode;
use ratatui::widgets::ListState;

use crate::destination_name;

const PAGE: isize = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Folders,
    Emails,
}

/// Ce que la boucle doit faire après une touche.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Stay,
    Back,
    Quit,
    Next,
    Previous,
    Reload,
}

/// Ce que l'écran affiche et où se trouve le curseur.
pub struct App {
    pub account: String,
    plan: SortPlan,
    pub focus: Pane,
    // `ListState` retient la ligne choisie et le défilement d'une liste.
    pub folders: ListState,
    pub emails: ListState,
}

impl App {
    pub fn new(account: &str, plan: SortPlan) -> Self {
        Self {
            account: account.to_owned(),
            plan,
            focus: Pane::Folders,
            folders: ListState::default().with_selected(Some(0)),
            emails: ListState::default().with_selected(Some(0)),
        }
    }

    /// Les dossiers du plan, puis les mails sans règle.
    pub fn section_count(&self) -> usize {
        self.plan.groups.len() + 1
    }

    pub fn section(&self, index: usize) -> (&str, &[Email]) {
        match self.plan.groups.get(index) {
            Some(group) => (destination_name(&group.destination), &group.emails),
            None => ("Sans règle", &self.plan.unmatched),
        }
    }

    pub fn selected_section(&self) -> usize {
        self.folders.selected().unwrap_or(0)
    }

    pub fn is_new_folder(&self, name: &str) -> bool {
        self.plan.folders_to_create.iter().any(|new| new == name)
    }

    pub fn handle(&mut self, key: KeyCode) -> Action {
        match key {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Tab => return Action::Next,
            KeyCode::BackTab => return Action::Previous,
            KeyCode::Char('r') => return Action::Reload,
            // Depuis les mails, Échap revient d'abord aux dossiers.
            KeyCode::Esc if self.focus == Pane::Folders => return Action::Back,
            KeyCode::Up | KeyCode::Char('k') => self.scroll(-1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll(1),
            KeyCode::PageUp => self.scroll(-PAGE),
            KeyCode::PageDown => self.scroll(PAGE),
            KeyCode::Right | KeyCode::Enter => self.focus = Pane::Emails,
            KeyCode::Left | KeyCode::Esc => self.focus = Pane::Folders,
            _ => {}
        }
        Action::Stay
    }

    fn scroll(&mut self, delta: isize) {
        match self.focus {
            Pane::Folders => {
                let before = self.selected_section();
                let after = moved(before, delta, self.section_count());
                if after != before {
                    self.folders.select(Some(after));
                    // Chaque dossier se lit depuis le début.
                    self.emails = ListState::default().with_selected(Some(0));
                }
            }
            Pane::Emails => {
                let count = self.section(self.selected_section()).1.len();
                let current = self.emails.selected().unwrap_or(0);
                self.emails.select(Some(moved(current, delta, count)));
            }
        }
    }
}

/// La nouvelle ligne, sans sortir de la liste.
fn moved(current: usize, delta: isize, count: usize) -> usize {
    current
        .saturating_add_signed(delta)
        .min(count.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let email = |id: &str| Email {
            id: id.into(),
            sender: "a@b.fr".into(),
            sender_name: String::new(),
            subject: String::new(),
        };
        App::new(
            "perso",
            SortPlan {
                groups: Vec::new(),
                folders_to_create: Vec::new(),
                unmatched: vec![email("1"), email("2")],
            },
        )
    }

    #[test]
    fn the_cursor_stays_inside_the_list() {
        let mut app = app();
        app.handle(KeyCode::Right);

        app.handle(KeyCode::PageDown);
        assert_eq!(app.emails.selected(), Some(1));
        app.handle(KeyCode::PageUp);
        assert_eq!(app.emails.selected(), Some(0));
    }

    #[test]
    fn escape_goes_back_one_level_at_a_time() {
        let mut app = app();
        app.handle(KeyCode::Right);

        assert_eq!(app.handle(KeyCode::Esc), Action::Stay);
        assert_eq!(app.handle(KeyCode::Esc), Action::Back);
        assert_eq!(app.handle(KeyCode::Char('q')), Action::Quit);
    }
}
