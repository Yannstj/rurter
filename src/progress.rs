use std::io::{IsTerminal, Write, stderr};

use application::{Progress, Step};

/// Un compteur réécrit sur la même ligne.
pub struct TerminalProgress;

impl Progress for TerminalProgress {
    fn advance(&self, step: Step, done: usize, total: usize) {
        let mut output = stderr();
        // Rien dans les journaux de Docker ou un fichier : chaque mise à jour y ferait du bruit.
        if !output.is_terminal() {
            return;
        }
        // `\r` revient au début de la ligne ; le saut de ligne n'arrive qu'à la fin.
        let end = if done >= total { "\n" } else { "" };
        // Un affichage raté ne doit pas interrompre un tri.
        let _ = write!(output, "\r{}{end}", line(step, done, total));
        let _ = output.flush();
    }
}

fn line(step: Step, done: usize, total: usize) -> String {
    let label = match step {
        Step::Reading => "Reading",
        Step::Moving => "Moving",
    };
    format!("{label} {done}/{total}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_step_and_the_count() {
        assert_eq!(line(Step::Reading, 120, 500), "Reading 120/500");
    }
}
