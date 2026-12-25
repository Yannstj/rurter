#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Reading,
    Moving,
}

/// Port d'affichage de l'avancement : le terminal aujourd'hui, une autre interface plus tard.
pub trait Progress: Send + Sync {
    fn advance(&self, step: Step, done: usize, total: usize);
}

pub struct NoProgress;

impl Progress for NoProgress {
    fn advance(&self, _: Step, _: usize, _: usize) {}
}
