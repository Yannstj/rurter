use crate::{Category, Email};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Matcher {
    Sender(String),
    /// Nom affiché exact : distingue plusieurs éditions envoyées depuis la même adresse.
    SenderName(String),
    Domain(String),
    SubjectContains(String),
}

impl Matcher {
    fn matches(&self, email: &Email) -> bool {
        // `match` doit couvrir toutes les variantes, sinon le code ne compile pas.
        match self {
            Matcher::Sender(address) => email.sender.eq_ignore_ascii_case(address),
            Matcher::SenderName(name) => email.sender_name.to_lowercase() == name.to_lowercase(),
            Matcher::Domain(expected) => email
                .sender_domain()
                .is_some_and(|domain| is_same_or_subdomain(domain, expected)),
            Matcher::SubjectContains(keyword) => email
                .subject
                .to_lowercase()
                .contains(&keyword.to_lowercase()),
        }
    }
}

fn is_same_or_subdomain(domain: &str, expected: &str) -> bool {
    let domain = domain.to_ascii_lowercase();
    let expected = expected.to_ascii_lowercase();
    // Le point évite que `faux-sncf.fr` passe pour `sncf.fr`.
    domain == expected || domain.ends_with(&format!(".{expected}"))
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub matcher: Matcher,
    pub category: Category,
}

#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    rules: Vec<Rule>,
}

impl RuleSet {
    pub fn new(rules: Vec<Rule>) -> Self {
        Self { rules }
    }

    /// La première règle qui correspond gagne : l'ordre fait la priorité.
    pub fn classify(&self, email: &Email) -> Option<&Category> {
        self.rules
            .iter()
            .find(|rule| rule.matcher.matches(email))
            .map(|rule| &rule.category)
    }

    /// La première règle qui vise l'expéditeur de ce mail, et son rang. Les règles sur
    /// l'objet sont ignorées : elles touchent aussi les autres expéditeurs.
    pub fn find_by_sender(&self, email: &Email) -> Option<(usize, &Rule)> {
        self.rules.iter().enumerate().find(|(_, rule)| {
            !matches!(rule.matcher, Matcher::SubjectContains(_)) && rule.matcher.matches(email)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn email(sender: &str, subject: &str) -> Email {
        Email {
            id: "1".into(),
            sender: sender.into(),
            sender_name: String::new(),
            subject: subject.into(),
        }
    }

    fn rule(matcher: Matcher, category: &str) -> Rule {
        Rule {
            matcher,
            category: Category(category.into()),
        }
    }

    fn category_of(matcher: Matcher, email: &Email) -> Option<Category> {
        RuleSet::new(vec![rule(matcher, "Voyage")])
            .classify(email)
            .cloned()
    }

    #[test]
    fn matches_sender_ignoring_case() {
        let matcher = Matcher::Sender("info@sncf.fr".into());

        assert!(category_of(matcher, &email("Info@SNCF.fr", "")).is_some());
    }

    #[test]
    fn matches_the_exact_sender_name() {
        let matcher = Matcher::SenderName("TLDR".into());
        let named = |name: &str| Email {
            sender_name: name.into(),
            ..email("dan@a.fr", "")
        };

        assert!(category_of(matcher.clone(), &named("tldr")).is_some());
        assert!(category_of(matcher, &named("TLDR AI")).is_none());
    }

    #[test]
    fn matches_domain_and_subdomains_only() {
        let matcher = Matcher::Domain("sncf.fr".into());

        assert!(category_of(matcher.clone(), &email("a@sncf.fr", "")).is_some());
        assert!(category_of(matcher.clone(), &email("a@mail.sncf.fr", "")).is_some());
        assert!(category_of(matcher.clone(), &email("a@faux-sncf.fr", "")).is_none());
        assert!(category_of(matcher, &email("sans-arobase", "")).is_none());
    }

    #[test]
    fn matches_subject_keyword_ignoring_case() {
        let matcher = Matcher::SubjectContains("réservation".into());

        assert!(category_of(matcher, &email("a@b.fr", "Votre RÉSERVATION")).is_some());
    }

    #[test]
    fn first_matching_rule_wins() {
        let rules = RuleSet::new(vec![
            rule(Matcher::Sender("a@b.fr".into()), "Personnel"),
            rule(Matcher::Domain("b.fr".into()), "Marketing"),
        ]);

        assert_eq!(
            rules.classify(&email("a@b.fr", "")),
            Some(&Category("Personnel".into()))
        );
    }

    #[test]
    fn a_subject_rule_does_not_belong_to_a_sender() {
        let rules = RuleSet::new(vec![
            rule(Matcher::SubjectContains("facture".into()), "Compta"),
            rule(Matcher::Domain("b.fr".into()), "Achats"),
        ]);

        let found = rules.find_by_sender(&email("a@b.fr", "Votre facture"));

        assert_eq!(found.map(|(index, _)| index), Some(1));
    }

    #[test]
    fn unknown_email_has_no_category() {
        assert_eq!(RuleSet::default().classify(&email("a@b.fr", "")), None);
    }
}
