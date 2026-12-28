use std::collections::HashSet;

use application::{SenderCount, SortPlan, count_senders};
use domain::{Category, Email, Rule};
use ratatui::crossterm::event::KeyCode;
use ratatui::widgets::ListState;

use super::rule_form::{RuleEdit, RuleForm, Step};
use crate::destination_name;

const PAGE: isize = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Folders,
    Emails,
}

/// La question posée avant de toucher à la boîte.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Modal {
    Sort,
    /// Le nombre de mails que l'annulation remettrait.
    Undo(usize),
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
    /// Trier les mails cochés, confirmation faite.
    Sort,
    AskUndo,
    /// Annuler le dernier tri, confirmation faite.
    Undo,
    /// Ouvrir le formulaire : il lui faut d'abord les dossiers des règles.
    AskRule,
    /// Écrire ce que le formulaire a décidé.
    WriteRule,
}

/// Ce qu'on retrouve après avoir relu la boîte.
pub struct Resume {
    unchecked: HashSet<String>,
    screen: Option<SendersScreen>,
    notice: Option<String>,
}

struct SendersScreen {
    unmatched_only: bool,
    cursor: Option<usize>,
    from_home: bool,
}

impl Resume {
    /// Après une lecture abandonnée, rouvrir la boîte n'a pas à revenir sur les expéditeurs.
    pub fn forget_screen(&mut self) {
        self.screen = None;
    }
}

/// La liste des expéditeurs, ouverte par-dessus les dossiers.
pub struct Senders {
    all: Vec<SenderCount>,
    pub unmatched_only: bool,
    pub cursor: ListState,
    /// Ouverte depuis l'accueil : Échap y retourne.
    from_home: bool,
}

impl Senders {
    pub fn visible(&self) -> impl Iterator<Item = &SenderCount> {
        self.all
            .iter()
            .filter(|sender| !self.unmatched_only || sender.category.is_none())
    }

    fn selected(&self) -> Option<&SenderCount> {
        self.visible().nth(self.cursor.selected()?)
    }
}

/// Ce que l'écran affiche et où se trouve le curseur.
pub struct App {
    pub account: String,
    plan: SortPlan,
    /// Les mails à laisser en place. Vide au départ : tout est coché.
    unchecked: HashSet<String>,
    pub modal: Option<Modal>,
    /// Le résultat de la dernière action, effacé à la touche suivante.
    pub notice: Option<String>,
    pub focus: Pane,
    // `ListState` retient la ligne choisie et le défilement d'une liste.
    pub folders: ListState,
    pub emails: ListState,
    pub senders: Option<Senders>,
    pub rule_form: Option<RuleForm>,
    rule_edit: Option<RuleEdit>,
}

impl App {
    pub fn new(account: &str, plan: SortPlan) -> Self {
        Self {
            account: account.to_owned(),
            plan,
            unchecked: HashSet::new(),
            modal: None,
            notice: None,
            focus: Pane::Folders,
            folders: ListState::default().with_selected(Some(0)),
            emails: ListState::default().with_selected(Some(0)),
            senders: None,
            rule_form: None,
            rule_edit: None,
        }
    }

    /// Ouvre le formulaire pour l'expéditeur choisi.
    pub fn open_rule_form(&mut self, folders: Vec<String>, existing: Option<(usize, Rule)>) {
        if let Some(sender) = self.senders.as_ref().and_then(Senders::selected) {
            let form = RuleForm::new(&sender.sender, &sender.sender_name, folders, existing);
            self.rule_form = Some(form);
        }
    }

    /// Un mail de l'expéditeur choisi, pour chercher la règle qui le range.
    pub fn selected_email(&self) -> Option<&Email> {
        let sender = self.senders.as_ref()?.selected()?;
        self.plan
            .groups
            .iter()
            .flat_map(|group| &group.emails)
            .chain(&self.plan.unmatched)
            .find(|email| {
                email.sender.to_lowercase() == sender.sender
                    && email.sender_name == sender.sender_name
            })
    }

    pub fn take_rule_edit(&mut self) -> Option<RuleEdit> {
        self.rule_edit.take()
    }

    pub fn into_resume(self, notice: Option<String>) -> Resume {
        let screen = self.senders.map(|list| SendersScreen {
            unmatched_only: list.unmatched_only,
            cursor: list.cursor.selected(),
            from_home: list.from_home,
        });
        Resume {
            unchecked: self.unchecked,
            screen,
            notice,
        }
    }

    pub fn restore(&mut self, resume: Resume) {
        self.unchecked = resume.unchecked;
        // Un mail parti ou sorti de son dossier ne compte plus parmi les décochés.
        let present: HashSet<&str> = self
            .plan
            .groups
            .iter()
            .flat_map(|group| &group.emails)
            .map(|email| email.id.as_str())
            .collect();
        self.unchecked.retain(|id| present.contains(id.as_str()));
        if let Some(screen) = resume.screen {
            self.open_senders(screen.from_home);
            if let Some(senders) = &mut self.senders {
                senders.unmatched_only = screen.unmatched_only;
                senders.cursor.select(screen.cursor);
            }
        }
        self.notice = resume.notice;
    }

    pub fn open_senders(&mut self, from_home: bool) {
        // La catégorie vient du plan : c'est le dossier où le tri rangerait le mail.
        let matched = self.plan.groups.iter().flat_map(|group| {
            let category = Category(destination_name(&group.destination).to_owned());
            group
                .emails
                .iter()
                .map(move |email| (email, Some(category.clone())))
        });
        let unmatched = self.plan.unmatched.iter().map(|email| (email, None));
        self.senders = Some(Senders {
            all: count_senders(matched.chain(unmatched)),
            unmatched_only: false,
            cursor: ListState::default().with_selected(Some(0)),
            from_home,
        });
    }

    /// Les dossiers, sans « Sans règle ».
    pub fn group_count(&self) -> usize {
        self.plan.groups.len()
    }

    /// Les dossiers du plan, puis les mails sans règle.
    pub fn section_count(&self) -> usize {
        self.group_count() + 1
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

    pub fn is_checked(&self, email: &Email) -> bool {
        !self.unchecked.contains(&email.id)
    }

    pub fn checked_count(&self, index: usize) -> usize {
        let (_, emails) = self.section(index);
        emails.iter().filter(|email| self.is_checked(email)).count()
    }

    pub fn total_checked(&self) -> usize {
        (0..self.group_count())
            .map(|index| self.checked_count(index))
            .sum()
    }

    pub fn unchecked_count(&self) -> usize {
        self.unchecked.len()
    }

    pub fn unmatched_count(&self) -> usize {
        self.plan.unmatched.len()
    }

    /// Le plan réduit aux mails cochés.
    pub fn into_plan(self) -> SortPlan {
        let unchecked = self.unchecked;
        let mut plan = self.plan;
        for group in &mut plan.groups {
            group.emails.retain(|email| !unchecked.contains(&email.id));
        }
        // Un dossier vidé serait quand même créé.
        plan.groups.retain(|group| !group.emails.is_empty());
        plan
    }

    pub fn ask_undo(&mut self, count: usize) {
        if count == 0 {
            self.notice = Some("Rien à annuler.".to_owned());
        } else {
            self.modal = Some(Modal::Undo(count));
        }
    }

    pub fn handle(&mut self, key: KeyCode) -> Action {
        self.notice = None;
        // Ctrl+C quitte partout, même quand les lettres s'écrivent dans le formulaire.
        if key == KeyCode::Null {
            return Action::Quit;
        }
        if let Some(modal) = self.modal {
            return self.answer(modal, key);
        }
        if self.rule_form.is_some() {
            return self.fill_rule(key);
        }
        if self.senders.is_some() {
            return self.browse_senders(key);
        }
        match key {
            KeyCode::Char('e') => self.open_senders(false),
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Tab => return Action::Next,
            KeyCode::BackTab => return Action::Previous,
            KeyCode::Char('r') => return Action::Reload,
            KeyCode::Char('u') => return Action::AskUndo,
            KeyCode::Char('s') => self.ask_sort(),
            KeyCode::Char(' ') => self.toggle(),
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

    fn fill_rule(&mut self, key: KeyCode) -> Action {
        let Some(form) = &mut self.rule_form else {
            return Action::Stay;
        };
        match form.handle(key) {
            Step::Open => Action::Stay,
            Step::Cancel => {
                self.rule_form = None;
                Action::Stay
            }
            Step::Confirm(edit) => {
                self.rule_form = None;
                self.rule_edit = Some(edit);
                Action::WriteRule
            }
        }
    }

    fn browse_senders(&mut self, key: KeyCode) -> Action {
        let Some(senders) = &mut self.senders else {
            return Action::Stay;
        };
        let delta = match key {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Esc | KeyCode::Left => {
                let from_home = senders.from_home;
                self.senders = None;
                return if from_home {
                    Action::Back
                } else {
                    Action::Stay
                };
            }
            KeyCode::Char('f') => {
                senders.unmatched_only = !senders.unmatched_only;
                senders.cursor = ListState::default().with_selected(Some(0));
                return Action::Stay;
            }
            KeyCode::Enter if senders.selected().is_some() => return Action::AskRule,
            KeyCode::Char('r') => return Action::Reload,
            KeyCode::Up | KeyCode::Char('k') => -1,
            KeyCode::Down | KeyCode::Char('j') => 1,
            KeyCode::PageUp => -PAGE,
            KeyCode::PageDown => PAGE,
            _ => return Action::Stay,
        };
        let count = senders.visible().count();
        let current = senders.cursor.selected().unwrap_or(0);
        senders.cursor.select(Some(moved(current, delta, count)));
        Action::Stay
    }

    /// Tant que la question est posée, seules la réponse et l'annulation comptent.
    fn answer(&mut self, modal: Modal, key: KeyCode) -> Action {
        match key {
            KeyCode::Enter => {
                self.modal = None;
                match modal {
                    Modal::Sort => Action::Sort,
                    Modal::Undo(_) => Action::Undo,
                }
            }
            KeyCode::Esc | KeyCode::Char('q' | 'n') => {
                self.modal = None;
                Action::Stay
            }
            _ => Action::Stay,
        }
    }

    fn ask_sort(&mut self) {
        if self.total_checked() == 0 {
            self.notice = Some("Rien à trier.".to_owned());
        } else {
            self.modal = Some(Modal::Sort);
        }
    }

    /// Coche ou décoche le mail choisi, ou tout le dossier.
    fn toggle(&mut self) {
        let section = self.selected_section();
        // « Sans règle » ne bouge jamais : rien à cocher.
        let Some(group) = self.plan.groups.get(section) else {
            return;
        };
        match self.focus {
            Pane::Emails => {
                let selected = self.emails.selected();
                if let Some(email) = selected.and_then(|index| group.emails.get(index))
                    && !self.unchecked.remove(&email.id)
                {
                    self.unchecked.insert(email.id.clone());
                }
            }
            Pane::Folders => {
                let any_checked = group
                    .emails
                    .iter()
                    .any(|email| !self.unchecked.contains(&email.id));
                for email in &group.emails {
                    if any_checked {
                        self.unchecked.insert(email.id.clone());
                    } else {
                        self.unchecked.remove(&email.id);
                    }
                }
            }
        }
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
    use application::{
        Folder, MailError, MailOrganizer, MailProvider, MoveOutcome, Target, plan_sort,
    };
    use domain::{Category, Matcher, Rule, RuleSet};

    use super::*;

    fn email(id: &str, sender: &str) -> Email {
        Email {
            id: id.into(),
            sender: sender.into(),
            sender_name: String::new(),
            subject: String::new(),
        }
    }

    struct FakeMailbox;

    impl MailProvider for FakeMailbox {
        async fn latest(&self, _: usize) -> Result<Vec<Email>, MailError> {
            Ok(vec![
                email("1", "a@voyage.fr"),
                email("2", "b@voyage.fr"),
                email("3", "c@jeux.fr"),
                email("4", "d@inconnu.fr"),
            ])
        }
    }

    impl MailOrganizer for FakeMailbox {
        async fn folders(&self) -> Result<Vec<Folder>, MailError> {
            Ok(Vec::new())
        }

        async fn create_folder(&self, _: &str) -> Result<Folder, MailError> {
            unreachable!("préparer le plan ne crée rien")
        }

        async fn move_email(&self, _: &str, _: Target<'_>) -> Result<MoveOutcome, MailError> {
            unreachable!("préparer le plan ne déplace rien")
        }
    }

    /// Deux dossiers, dans l'ordre Jeux puis Voyage, et un mail sans règle.
    async fn app() -> App {
        let rule = |domain: &str, category: &str| Rule {
            matcher: Matcher::Domain(domain.into()),
            category: Category(category.into()),
        };
        let rules = RuleSet::new(vec![rule("voyage.fr", "Voyage"), rule("jeux.fr", "Jeux")]);
        let plan = plan_sort(&FakeMailbox, &FakeMailbox, &rules, 10)
            .await
            .unwrap();
        App::new("perso", plan)
    }

    #[tokio::test]
    async fn the_cursor_stays_inside_the_list() {
        let mut app = app().await;
        app.handle(KeyCode::Right);

        app.handle(KeyCode::PageDown);
        assert_eq!(app.emails.selected(), Some(0));
        app.handle(KeyCode::Left);
        app.handle(KeyCode::PageDown);
        assert_eq!(app.selected_section(), 2);
    }

    #[tokio::test]
    async fn escape_goes_back_one_level_at_a_time() {
        let mut app = app().await;
        app.handle(KeyCode::Right);

        assert_eq!(app.handle(KeyCode::Esc), Action::Stay);
        assert_eq!(app.handle(KeyCode::Esc), Action::Back);
        assert_eq!(app.handle(KeyCode::Char('q')), Action::Quit);
    }

    #[tokio::test]
    async fn unchecked_emails_stay_out_of_the_plan() {
        let mut app = app().await;
        // Tout le dossier Jeux, puis le premier mail de Voyage.
        app.handle(KeyCode::Char(' '));
        app.handle(KeyCode::Down);
        app.handle(KeyCode::Right);
        app.handle(KeyCode::Char(' '));
        assert_eq!(app.total_checked(), 1);

        let plan = app.into_plan();

        assert_eq!(plan.groups.len(), 1);
        assert_eq!(plan.groups[0].emails[0].id, "2");
    }

    #[tokio::test]
    async fn senders_can_be_narrowed_to_those_without_a_rule() {
        let mut app = app().await;
        app.open_senders(true);
        let count = |app: &App| app.senders.as_ref().map(|list| list.visible().count());
        assert_eq!(count(&app), Some(4));

        app.handle(KeyCode::Char('f'));
        assert_eq!(count(&app), Some(1));

        assert_eq!(app.handle(KeyCode::Esc), Action::Back);
        assert!(app.senders.is_none());
    }

    #[tokio::test]
    async fn sorting_needs_a_confirmation() {
        let mut app = app().await;

        assert_eq!(app.handle(KeyCode::Char('s')), Action::Stay);
        assert_eq!(app.handle(KeyCode::Esc), Action::Stay);
        assert!(app.modal.is_none());

        app.handle(KeyCode::Char('s'));
        assert_eq!(app.handle(KeyCode::Enter), Action::Sort);
    }
}
