use std::collections::HashMap;

use crate::{
    Account, DecisionStore, MailOrganizer, MoveOutcome, Progress, SortError, Step, StoreError,
    Target, UserId,
};

#[derive(Default)]
pub struct UndoReport {
    pub restored: usize,
    pub gone: usize,
    pub errors: Vec<SortError>,
}

/// Remet dans la boîte de réception les mails du dernier tri.
/// Un échec laisse le mail dans ce tri : relancer réessaie.
pub async fn undo_last_sort(
    organizer: &impl MailOrganizer,
    decisions: &impl DecisionStore,
    user: &UserId,
    account: &Account,
    progress: &dyn Progress,
) -> Result<UndoReport, StoreError> {
    let mut report = UndoReport::default();

    let run = decisions.last_run(user, account)?;
    if run.is_empty() {
        return Ok(report);
    }
    let folders: HashMap<String, String> = match organizer.folders().await {
        Ok(folders) => folders
            .into_iter()
            .map(|folder| (folder.name.to_lowercase(), folder.id))
            .collect(),
        Err(error) => {
            report.errors.push(error.into());
            return Ok(report);
        }
    };

    let total = run.len();
    for (index, decision) in run.into_iter().enumerate() {
        progress.advance(Step::Moving, index + 1, total);
        let folder = folders
            .get(&decision.destination.to_lowercase())
            .map(String::as_str);
        match organizer
            .move_email(&decision.email_id, Target::Inbox { folder })
            .await
        {
            Ok(MoveOutcome::Moved) => report.restored += 1,
            Ok(MoveOutcome::Gone) => report.gone += 1,
            Err(error) => {
                report.errors.push(error.into());
                continue;
            }
        }
        if let Err(error) = decisions.mark_undone(user, &decision) {
            report.errors.push(error.into());
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::SystemTime;

    use super::*;
    use crate::NoProgress;
    use crate::{Decision, Folder, MailError, Provider, Source};

    struct FakeOrganizer;

    impl MailOrganizer for FakeOrganizer {
        async fn folders(&self) -> Result<Vec<Folder>, MailError> {
            Ok(vec![Folder {
                id: "id-voyage".into(),
                name: "voyage".into(),
            }])
        }

        async fn create_folder(&self, _: &str) -> Result<Folder, MailError> {
            unreachable!()
        }

        async fn move_email(&self, id: &str, target: Target<'_>) -> Result<MoveOutcome, MailError> {
            assert!(matches!(
                target,
                Target::Inbox {
                    folder: Some("id-voyage")
                }
            ));
            match id {
                "ok" => Ok(MoveOutcome::Moved),
                "disparu" => Ok(MoveOutcome::Gone),
                _ => Err(MailError("réseau".into())),
            }
        }
    }

    #[derive(Default)]
    struct FakeDecisions {
        undone: Mutex<Vec<String>>,
    }

    impl DecisionStore for FakeDecisions {
        fn record(&self, _: &UserId, _: &Decision) -> Result<(), StoreError> {
            unreachable!()
        }

        fn history(&self, _: &UserId, _: &Account, _: usize) -> Result<Vec<Decision>, StoreError> {
            unreachable!()
        }

        fn last_run(&self, _: &UserId, _: &Account) -> Result<Vec<Decision>, StoreError> {
            Ok(["ok", "disparu", "échec"]
                .map(|id| Decision {
                    account: "outlook".into(),
                    run_id: 1,
                    email_id: id.into(),
                    sender: String::new(),
                    subject: String::new(),
                    destination: "Voyage".into(),
                    source: Source::Rule,
                    decided_at: SystemTime::UNIX_EPOCH,
                    undone: false,
                })
                .to_vec())
        }

        fn mark_undone(&self, _: &UserId, decision: &Decision) -> Result<(), StoreError> {
            self.undone.lock().unwrap().push(decision.email_id.clone());
            Ok(())
        }
    }

    #[tokio::test]
    async fn keeps_failed_moves_so_they_can_be_retried() {
        let decisions = FakeDecisions::default();

        let report = undo_last_sort(
            &FakeOrganizer,
            &decisions,
            &UserId::local(),
            &Account::default_for(Provider::Outlook),
            &NoProgress,
        )
        .await
        .unwrap();

        assert_eq!(
            (report.restored, report.gone, report.errors.len()),
            (1, 1, 1)
        );
        assert_eq!(*decisions.undone.lock().unwrap(), ["ok", "disparu"]);
    }
}
