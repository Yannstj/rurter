use crate::{
    DecisionStore, MailOrganizer, MoveOutcome, Provider, SortError, StoreError, Target, UserId,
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
    provider: Provider,
) -> Result<UndoReport, StoreError> {
    let mut report = UndoReport::default();

    for decision in decisions.last_run(user, provider)? {
        match organizer
            .move_email(&decision.email_id, Target::Inbox)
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
    use crate::{Decision, Folder, MailError, Source};

    struct FakeOrganizer;

    impl MailOrganizer for FakeOrganizer {
        async fn folders(&self) -> Result<Vec<Folder>, MailError> {
            unreachable!()
        }

        async fn create_folder(&self, _: &str) -> Result<Folder, MailError> {
            unreachable!()
        }

        async fn move_email(&self, id: &str, _: Target<'_>) -> Result<MoveOutcome, MailError> {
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

        fn history(&self, _: &UserId, _: Provider, _: usize) -> Result<Vec<Decision>, StoreError> {
            unreachable!()
        }

        fn last_run(&self, _: &UserId, _: Provider) -> Result<Vec<Decision>, StoreError> {
            Ok(["ok", "disparu", "échec"]
                .map(|id| Decision {
                    provider: Provider::Outlook,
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
            Provider::Outlook,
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
