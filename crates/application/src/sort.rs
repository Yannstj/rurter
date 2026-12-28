use std::collections::{BTreeMap, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

use domain::{Category, Email, RuleSet};
use thiserror::Error;

use crate::{
    Account, Decision, DecisionStore, MailError, MailOrganizer, MailProvider, MoveOutcome,
    Progress, Source, Step, StoreError, Target, UserId,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    Junk,
    Folder(String),
}

pub struct SortGroup {
    pub destination: Destination,
    pub emails: Vec<Email>,
    /// Absent pour le courrier indésirable et les dossiers pas encore créés.
    folder_id: Option<String>,
}

pub struct SortPlan {
    pub groups: Vec<SortGroup>,
    pub folders_to_create: Vec<String>,
    /// Les mails sans règle, laissés en place.
    pub unmatched: Vec<Email>,
}

#[derive(Debug, Error)]
pub enum SortError {
    #[error(transparent)]
    Mail(#[from] MailError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Default)]
pub struct SortReport {
    pub moved: usize,
    pub errors: Vec<SortError>,
}

/// Décide quoi faire, sans rien modifier.
pub async fn plan_sort(
    mailbox: &impl MailProvider,
    organizer: &impl MailOrganizer,
    rules: &RuleSet,
    limit: usize,
) -> Result<SortPlan, MailError> {
    let emails = mailbox.latest(limit).await?;
    let existing: HashMap<String, String> = organizer
        .folders()
        .await?
        .into_iter()
        .map(|folder| (folder.name.to_lowercase(), folder.id))
        .collect();

    // La clé en minuscules évite de créer à la fois « Voyage » et « voyage ».
    let mut groups: BTreeMap<String, SortGroup> = BTreeMap::new();
    let mut unmatched = Vec::new();
    for email in emails {
        let Some(category) = rules.classify(&email) else {
            unmatched.push(email);
            continue;
        };
        let key = category.0.to_lowercase();
        groups
            .entry(key.clone())
            .or_insert_with(|| {
                let (destination, folder_id) = if category.is_junk() {
                    (Destination::Junk, None)
                } else {
                    let folder_id = existing.get(&key).cloned();
                    (Destination::Folder(category.0.clone()), folder_id)
                };
                SortGroup {
                    destination,
                    emails: Vec::new(),
                    folder_id,
                }
            })
            .emails
            .push(email);
    }

    let groups: Vec<SortGroup> = groups.into_values().collect();
    let folders_to_create = groups
        .iter()
        .filter_map(|group| match (&group.destination, &group.folder_id) {
            (Destination::Folder(name), None) => Some(name.clone()),
            _ => None,
        })
        .collect();

    Ok(SortPlan {
        groups,
        folders_to_create,
        unmatched,
    })
}

/// Applique le plan et note chaque déplacement. Un déplacement raté n'arrête pas les autres,
/// mais un déplacement impossible à noter arrête le tri.
pub async fn apply_sort(
    organizer: &impl MailOrganizer,
    decisions: &impl DecisionStore,
    user: &UserId,
    account: &Account,
    plan: SortPlan,
    progress: &dyn Progress,
) -> SortReport {
    let mut report = SortReport::default();
    let run_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64);

    let total = plan.groups.iter().map(|group| group.emails.len()).sum();
    let mut done = 0;
    for group in plan.groups {
        let folder_id = match (&group.destination, group.folder_id) {
            (Destination::Folder(name), None) => match organizer.create_folder(name).await {
                Ok(folder) => Some(folder.id),
                Err(error) => {
                    report.errors.push(error.into());
                    continue;
                }
            },
            (_, folder_id) => folder_id,
        };

        let destination = match &group.destination {
            Destination::Junk => Category::JUNK,
            Destination::Folder(name) => name,
        };
        for email in group.emails {
            // Compté avant l'essai : un échec fait aussi avancer le compteur.
            done += 1;
            progress.advance(Step::Moving, done, total);
            let target = folder_id.as_deref().map_or(Target::Junk, Target::Folder);
            match organizer.move_email(&email.id, target).await {
                Ok(MoveOutcome::Moved) => {}
                Ok(MoveOutcome::Gone) => continue,
                Err(error) => {
                    report.errors.push(error.into());
                    continue;
                }
            }
            report.moved += 1;

            // Noté mail par mail : une interruption ne fait pas perdre ce qui est déjà déplacé.
            let decision = Decision {
                account: account.name().to_owned(),
                run_id,
                email_id: email.id,
                sender: email.sender,
                subject: email.subject,
                destination: destination.to_owned(),
                source: Source::Rule,
                decided_at: SystemTime::now(),
                undone: false,
            };
            if let Err(error) = decisions.record(user, &decision) {
                report.errors.push(error.into());
                // Sans historique, `undo` ne retrouverait pas les mails suivants.
                return report;
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use domain::{Category, Matcher, Rule};

    use super::*;
    use crate::Folder;
    use crate::{NoProgress, Provider};

    #[derive(Default)]
    struct FakeDecisions(Mutex<Vec<Decision>>);

    impl DecisionStore for FakeDecisions {
        fn record(&self, _: &UserId, decision: &Decision) -> Result<(), StoreError> {
            self.0.lock().unwrap().push(decision.clone());
            Ok(())
        }

        fn history(&self, _: &UserId, _: &Account, _: usize) -> Result<Vec<Decision>, StoreError> {
            Ok(self.0.lock().unwrap().clone())
        }

        fn last_run(&self, _: &UserId, _: &Account) -> Result<Vec<Decision>, StoreError> {
            unreachable!("le tri n'annule rien")
        }

        fn mark_undone(&self, _: &UserId, _: &Decision) -> Result<(), StoreError> {
            unreachable!("le tri n'annule rien")
        }
    }

    struct FakeMailbox;

    impl MailProvider for FakeMailbox {
        async fn latest(&self, _: usize) -> Result<Vec<Email>, MailError> {
            Ok(["a@voyage.fr", "b@jeux.fr", "c@pub.fr", "d@inconnu.fr"]
                .map(|sender| Email {
                    id: sender.into(),
                    sender: sender.into(),
                    sender_name: String::new(),
                    subject: String::new(),
                })
                .to_vec())
        }
    }

    // `Mutex` : comme `RefCell`, mais utilisable entre plusieurs threads.
    #[derive(Default)]
    struct FakeOrganizer {
        actions: Mutex<Vec<String>>,
    }

    impl FakeOrganizer {
        fn record(&self, action: String) {
            self.actions.lock().unwrap().push(action);
        }
    }

    impl MailOrganizer for FakeOrganizer {
        async fn folders(&self) -> Result<Vec<Folder>, MailError> {
            Ok(vec![Folder {
                id: "id-voyage".into(),
                name: "VOYAGE".into(),
            }])
        }

        async fn create_folder(&self, name: &str) -> Result<Folder, MailError> {
            self.record(format!("créer {name}"));
            Ok(Folder {
                id: format!("id-{name}"),
                name: name.into(),
            })
        }

        async fn move_email(
            &self,
            email_id: &str,
            target: Target<'_>,
        ) -> Result<MoveOutcome, MailError> {
            let destination = match target {
                Target::Inbox { .. } => "boîte",
                Target::Junk => "indésirables",
                Target::Folder(id) => id,
            };
            self.record(format!("{email_id} -> {destination}"));
            Ok(MoveOutcome::Moved)
        }
    }

    fn rules() -> RuleSet {
        let rule = |domain: &str, category: &str| Rule {
            matcher: Matcher::Domain(domain.into()),
            category: Category(category.into()),
        };
        RuleSet::new(vec![
            rule("voyage.fr", "Voyage"),
            rule("jeux.fr", "Jeux"),
            rule("pub.fr", "indésirables"),
        ])
    }

    struct FullDisk;

    impl DecisionStore for FullDisk {
        fn record(&self, _: &UserId, _: &Decision) -> Result<(), StoreError> {
            Err(StoreError("disque plein".into()))
        }

        fn history(&self, _: &UserId, _: &Account, _: usize) -> Result<Vec<Decision>, StoreError> {
            unreachable!("le tri ne lit pas l'historique")
        }

        fn last_run(&self, _: &UserId, _: &Account) -> Result<Vec<Decision>, StoreError> {
            unreachable!("le tri n'annule rien")
        }

        fn mark_undone(&self, _: &UserId, _: &Decision) -> Result<(), StoreError> {
            unreachable!("le tri n'annule rien")
        }
    }

    #[tokio::test]
    async fn sorting_stops_when_a_move_cannot_be_recorded() {
        let organizer = FakeOrganizer::default();
        let plan = plan_sort(&FakeMailbox, &organizer, &rules(), 10)
            .await
            .unwrap();

        let report = apply_sort(
            &organizer,
            &FullDisk,
            &UserId::local(),
            &Account::default_for(Provider::Outlook),
            plan,
            &NoProgress,
        )
        .await;

        assert_eq!(report.moved, 1);
        assert_eq!(report.errors.len(), 1);
        assert_eq!(
            *organizer.actions.lock().unwrap(),
            ["c@pub.fr -> indésirables"]
        );
    }

    #[tokio::test]
    async fn planning_modifies_nothing() {
        let organizer = FakeOrganizer::default();

        let plan = plan_sort(&FakeMailbox, &organizer, &rules(), 10)
            .await
            .unwrap();

        assert_eq!(plan.folders_to_create, ["Jeux"]);
        assert_eq!(plan.unmatched.len(), 1);
        assert!(organizer.actions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn applying_creates_missing_folders_and_moves_emails() {
        let organizer = FakeOrganizer::default();
        let plan = plan_sort(&FakeMailbox, &organizer, &rules(), 10)
            .await
            .unwrap();

        let decisions = FakeDecisions::default();
        let report = apply_sort(
            &organizer,
            &decisions,
            &UserId::local(),
            &Account::default_for(Provider::Outlook),
            plan,
            &NoProgress,
        )
        .await;

        let recorded: Vec<String> = decisions
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|decision| decision.destination.clone())
            .collect();
        assert_eq!(recorded, ["Indésirables", "Jeux", "Voyage"]);

        assert_eq!(report.moved, 3);
        assert_eq!(
            *organizer.actions.lock().unwrap(),
            [
                "c@pub.fr -> indésirables",
                "créer Jeux",
                "b@jeux.fr -> id-Jeux",
                "a@voyage.fr -> id-voyage",
            ]
        );
    }
}
