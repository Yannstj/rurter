use domain::{Matcher, Rule};
use ratatui::crossterm::event::KeyCode;
use ratatui::widgets::ListState;

/// Ce que la règle regarde.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Address,
    Domain,
    /// Distingue plusieurs lettres envoyées depuis la même adresse.
    Name,
}

/// Ce qu'il faut écrire dans le fichier de règles.
#[derive(Debug, Clone)]
pub enum RuleEdit {
    Add {
        matcher: Matcher,
        category: String,
    },
    /// `index` : le rang de la règle dans le fichier.
    Move {
        index: usize,
        matcher: Matcher,
        category: String,
    },
    Remove {
        index: usize,
        matcher: Matcher,
    },
}

pub enum Step {
    Open,
    Cancel,
    Confirm(RuleEdit),
}

pub struct RuleForm {
    pub address: String,
    pub name: String,
    pub scope: Scope,
    /// Les dossiers déjà cités par les règles.
    pub folders: Vec<String>,
    pub choice: ListState,
    pub input: String,
    /// La règle qui range déjà cet expéditeur, avec son rang : on la modifie.
    pub existing: Option<(usize, Rule)>,
    /// `Tab` a demandé de supprimer la règle existante.
    pub remove: bool,
}

impl RuleForm {
    pub fn new(
        address: &str,
        name: &str,
        folders: Vec<String>,
        existing: Option<(usize, Rule)>,
    ) -> Self {
        Self {
            address: address.to_owned(),
            name: name.to_owned(),
            scope: Scope::Address,
            folders,
            choice: ListState::default(),
            input: String::new(),
            existing,
            remove: false,
        }
    }

    fn domain(&self) -> Option<&str> {
        self.address.rsplit_once('@').map(|(_, domain)| domain)
    }

    pub fn matcher(&self) -> Matcher {
        if let Some((_, rule)) = &self.existing {
            return rule.matcher.clone();
        }
        match (self.scope, self.domain()) {
            (Scope::Domain, Some(domain)) => Matcher::Domain(domain.to_owned()),
            (Scope::Name, _) => Matcher::SenderName(self.name.clone()),
            _ => Matcher::Sender(self.address.clone()),
        }
    }

    pub fn handle(&mut self, key: KeyCode) -> Step {
        match key {
            KeyCode::Esc => return Step::Cancel,
            KeyCode::Enter => return self.confirm(),
            // La portée d'une règle existante ne change pas : `Tab` propose de la supprimer.
            KeyCode::Tab if self.existing.is_some() => self.remove = !self.remove,
            KeyCode::Tab => self.next_scope(),
            _ if self.remove => {}
            KeyCode::Up => self.pick(-1),
            KeyCode::Down => self.pick(1),
            KeyCode::Backspace => {
                self.input.pop();
                self.choice.select(None);
            }
            // Ici les lettres s'écrivent : `q`, `j` ou `f` ne sont plus des commandes.
            KeyCode::Char(letter) if !letter.is_control() => {
                // Après un choix dans la liste, taper commence un nouveau nom.
                if self.choice.selected().is_some() {
                    self.input.clear();
                    self.choice.select(None);
                }
                self.input.push(letter);
            }
            _ => {}
        }
        Step::Open
    }

    fn next_scope(&mut self) {
        let after_domain = if self.name.is_empty() {
            Scope::Address
        } else {
            Scope::Name
        };
        self.scope = match self.scope {
            Scope::Address if self.domain().is_some() => Scope::Domain,
            Scope::Address | Scope::Domain => after_domain,
            Scope::Name => Scope::Address,
        };
    }

    /// Choisir un dossier de la liste le recopie dans le champ.
    fn pick(&mut self, delta: isize) {
        let Some(last) = self.folders.len().checked_sub(1) else {
            return;
        };
        let index = self
            .choice
            .selected()
            .map_or(0, |current| current.saturating_add_signed(delta).min(last));
        self.choice.select(Some(index));
        self.input.clone_from(&self.folders[index]);
    }

    fn confirm(&self) -> Step {
        if self.remove
            && let Some((index, rule)) = &self.existing
        {
            return Step::Confirm(RuleEdit::Remove {
                index: *index,
                matcher: rule.matcher.clone(),
            });
        }
        let typed = self.input.trim();
        if typed.is_empty() {
            return Step::Open;
        }
        // « dev » tapé alors que « Dev » existe : on garde l'orthographe connue.
        let category = self
            .folders
            .iter()
            .find(|folder| folder.to_lowercase() == typed.to_lowercase())
            .map_or(typed, String::as_str)
            .to_owned();
        let matcher = self.matcher();
        match &self.existing {
            None => Step::Confirm(RuleEdit::Add { matcher, category }),
            Some((_, rule)) if rule.category.0 == category => Step::Cancel,
            Some((index, _)) => Step::Confirm(RuleEdit::Move {
                index: *index,
                matcher,
                category,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> RuleForm {
        let folders = vec!["Dev".into(), "Tech".into()];
        RuleForm::new("news@tldr.tech", "TLDR", folders, None)
    }

    fn confirmed(form: &mut RuleForm) -> Option<RuleEdit> {
        match form.handle(KeyCode::Enter) {
            Step::Confirm(rule) => Some(rule),
            _ => None,
        }
    }

    #[test]
    fn typing_reuses_the_spelling_of_a_known_folder() {
        let mut form = form();
        assert!(confirmed(&mut form).is_none());

        for letter in "tech".chars() {
            form.handle(KeyCode::Char(letter));
        }

        assert!(matches!(
            confirmed(&mut form),
            Some(RuleEdit::Add { category, matcher: Matcher::Sender(address) })
                if category == "Tech" && address == "news@tldr.tech"
        ));
    }

    #[test]
    fn tab_offers_to_remove_an_existing_rule() {
        let rule = Rule {
            matcher: Matcher::Domain("tldr.tech".into()),
            category: domain::Category("Tech".into()),
        };
        let mut form = RuleForm::new("news@tldr.tech", "TLDR", Vec::new(), Some((3, rule)));

        form.handle(KeyCode::Tab);

        assert!(matches!(
            confirmed(&mut form),
            Some(RuleEdit::Remove { index: 3, .. })
        ));
    }

    #[test]
    fn tab_widens_the_rule_to_the_domain_then_narrows_it_to_the_name() {
        let mut form = form();

        form.handle(KeyCode::Tab);
        assert!(matches!(form.matcher(), Matcher::Domain(domain) if domain == "tldr.tech"));
        form.handle(KeyCode::Tab);
        assert!(matches!(form.matcher(), Matcher::SenderName(name) if name == "TLDR"));
        form.handle(KeyCode::Tab);
        assert_eq!(form.scope, Scope::Address);
    }
}
