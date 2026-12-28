use std::fs::{self, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use domain::{Category, Email, Matcher, Rule, RuleSet};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
struct RulesFile {
    #[serde(default, rename = "rule")]
    rules: Vec<RuleEntry>,
}

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RuleEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    sender: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sender_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject_contains: Option<String>,
    category: String,
}

pub fn load(path: &Path) -> Result<RuleSet> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            eprintln!("{} introuvable : aucune règle appliquée.", path.display());
            return Ok(RuleSet::default());
        }
        Err(error) => return Err(error).context("lecture des règles impossible"),
    };
    parse(&content).with_context(|| format!("{} invalide", path.display()))
}

/// Les dossiers cités par les règles, plus le courrier indésirable.
pub fn categories(path: &Path) -> Result<Vec<String>> {
    let file: RulesFile =
        toml::from_str(&read(path)?).with_context(|| format!("{} invalide", path.display()))?;
    let mut categories: Vec<String> = file.rules.into_iter().map(|rule| rule.category).collect();
    categories.push("Indésirables".to_owned());
    categories.sort_by_key(|category| category.to_lowercase());
    categories.dedup_by_key(|category| category.to_lowercase());
    Ok(categories)
}

/// Ajoute une règle à la fin du fichier, sans réécrire le reste : les commentaires restent.
pub fn append(path: &Path, matcher: &Matcher, category: &str) -> Result<()> {
    let content = with_rule(&read(path)?, matcher, category)
        .with_context(|| format!("{} invalide", path.display()))?;
    save(path, &content)
}

/// La règle qui range l'expéditeur de ce mail, et son rang dans le fichier.
pub fn matching(path: &Path, email: &Email) -> Result<Option<(usize, Rule)>> {
    let rules = parse(&read(path)?).with_context(|| format!("{} invalide", path.display()))?;
    Ok(rules
        .find_by_sender(email)
        .map(|(index, rule)| (index, rule.clone())))
}

/// Change le dossier d'une règle, ou la supprime quand `category` vaut `None`.
pub fn change(path: &Path, index: usize, matcher: &Matcher, category: Option<&str>) -> Result<()> {
    let content = with_change(&read(path)?, index, matcher, category)
        .with_context(|| format!("{} non modifié", path.display()))?;
    save(path, &content)
}

fn with_change(
    content: &str,
    index: usize,
    matcher: &Matcher,
    category: Option<&str>,
) -> Result<String> {
    let mut expected = toml::from_str::<RulesFile>(content)?.rules;
    // Le fichier a pu être modifié à la main depuis l'ouverture du formulaire.
    let unchanged = expected
        .get(index)
        .is_some_and(|entry| to_rule(entry.clone()).is_ok_and(|rule| rule.matcher == *matcher));
    ensure!(unchanged, "les règles ont changé, relis la boîte (r)");

    // On retouche le texte, ligne par ligne, pour garder les commentaires.
    let mut lines: Vec<&str> = content.lines().collect();
    let headers: Vec<usize> = (0..lines.len())
        .filter(|&line| lines[line].trim_start().starts_with("[[rule]]"))
        .collect();
    ensure!(
        headers.len() == expected.len(),
        "format non pris en charge, modifie le fichier à la main"
    );
    let start = headers[index];
    let mut end = headers.get(index + 1).copied().unwrap_or(lines.len());
    // Les commentaires qui précèdent la règle suivante restent avec elle.
    while end > start + 1 && matches!(lines[end - 1].trim().chars().next(), None | Some('#')) {
        end -= 1;
    }

    let written;
    if let Some(category) = category {
        let line = (start..end)
            .find(|&line| lines[line].trim_start().starts_with("category"))
            .context("ligne `category` introuvable")?;
        written = with_category(lines[line], category)?;
        lines[line] = &written;
        expected[index].category = category.to_owned();
    } else {
        // La ligne vide qui séparait cette règle de la suivante part avec elle.
        if lines.get(end).is_some_and(|line| line.trim().is_empty()) {
            end += 1;
        }
        lines.drain(start..end);
        expected.remove(index);
    }

    let result = format!("{}\n", lines.join("\n").trim_end());
    // Seule la règle visée doit avoir changé.
    ensure!(
        toml::from_str::<RulesFile>(&result)?.rules == expected,
        "format non pris en charge, modifie le fichier à la main"
    );
    Ok(result)
}

/// La ligne `category` avec son nouveau dossier, son retrait et son commentaire gardés.
fn with_category(line: &str, category: &str) -> Result<String> {
    let value = toml::to_string(&RuleEntry {
        category: category.to_owned(),
        ..RuleEntry::default()
    })?;
    let indentation = &line[..line.len() - line.trim_start().len()];
    // Un `#` peut faire partie du nom : le commentaire commence au premier `#` avant lequel
    // la ligne est déjà complète.
    let comment = line
        .match_indices('#')
        .find(|&(at, _)| toml::from_str::<RuleEntry>(&line[..at]).is_ok())
        .map_or("", |(at, _)| &line[line[..at].trim_end().len()..]);
    Ok(format!("{indentation}{}{comment}", value.trim_end()))
}

fn save(path: &Path, content: &str) -> Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    // Un lien symbolique est suivi : on remplace sa cible, pas le lien.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    // Écrit à côté puis renommé : une coupure en route ne perd pas les règles.
    let temporary = target.with_extension("toml.tmp");
    // Créé lisible par son seul propriétaire, puis ouvert comme le fichier qu'il remplace.
    // Un nouveau fichier doit rester lisible par le conteneur Docker.
    let permissions = fs::metadata(&target).map_or_else(
        |_| Permissions::from_mode(0o644),
        |found| found.permissions(),
    );
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| file.write_all(content.as_bytes()))
        .and_then(|()| fs::set_permissions(&temporary, permissions))
        .and_then(|()| fs::rename(&temporary, &target))
        // Le temporaire contient les adresses : il ne doit pas traîner.
        .inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
        .with_context(|| format!("écriture de {} impossible", path.display()))
}

/// Un fichier absent se lit comme un fichier vide.
fn read(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(content),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error).context("lecture des règles impossible"),
    }
}

fn with_rule(content: &str, matcher: &Matcher, category: &str) -> Result<String> {
    let mut entry = RuleEntry {
        category: category.to_owned(),
        ..RuleEntry::default()
    };
    match matcher {
        Matcher::Sender(address) => entry.sender = Some(address.clone()),
        Matcher::SenderName(name) => entry.sender_name = Some(name.clone()),
        Matcher::Domain(domain) => entry.domain = Some(domain.clone()),
        Matcher::SubjectContains(keyword) => entry.subject_contains = Some(keyword.clone()),
    }
    // `toml` échappe les guillemets : un nom d'expéditeur vient de l'extérieur.
    let block = toml::to_string(&RulesFile { rules: vec![entry] })?;

    let kept = content.trim_end();
    let separator = if kept.is_empty() { "" } else { "\n\n" };
    let result = format!("{kept}{separator}{block}");
    // Relu avant d'écrire : mieux vaut refuser que casser le fichier.
    parse(&result)?;
    Ok(result)
}

fn parse(content: &str) -> Result<RuleSet> {
    let file: RulesFile = toml::from_str(content)?;
    let rules = file.rules.into_iter().map(to_rule).collect::<Result<_>>()?;
    Ok(RuleSet::new(rules))
}

fn to_rule(entry: RuleEntry) -> Result<Rule> {
    // Le `match` sur les quatre champs à la fois garantit qu'un seul est rempli.
    let matcher = match (
        entry.sender,
        entry.sender_name,
        entry.domain,
        entry.subject_contains,
    ) {
        (Some(sender), None, None, None) => Matcher::Sender(sender),
        (None, Some(name), None, None) => Matcher::SenderName(name),
        (None, None, Some(domain), None) => Matcher::Domain(domain),
        (None, None, None, Some(keyword)) => Matcher::SubjectContains(keyword),
        _ => bail!(
            "la règle « {} » doit avoir exactement un critère : sender, sender_name, domain ou subject_contains",
            entry.category
        ),
    };
    Ok(Rule {
        matcher,
        category: Category(entry.category),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rules() {
        assert!(parse("[[rule]]\ndomain = \"sncf.fr\"\ncategory = \"Voyage\"").is_ok());
    }

    #[test]
    fn a_new_rule_keeps_the_rest_of_the_file() {
        let content = "# Mes voyages\n[[rule]]\ndomain = \"sncf.fr\"\ncategory = \"Voyage\"\n";
        let matcher = Matcher::SenderName("Le \"Mag\"".into());

        let result = with_rule(content, &matcher, "Veille").unwrap();

        assert!(result.starts_with(content));
        assert!(parse(&result).is_ok());
    }

    #[test]
    fn changes_or_removes_only_the_chosen_rule() {
        let content = "# Voyages\n[[rule]]\ndomain = \"a.fr\"\ncategory = \"A\"\n\n\
                       # Jeux\n[[rule]]\ndomain = \"b.fr\"\ncategory = \"B\"\n";
        let matcher = Matcher::Domain("a.fr".into());

        let moved = with_change(content, 0, &matcher, Some("C")).unwrap();
        let removed = with_change(content, 0, &matcher, None).unwrap();

        assert_eq!(moved, content.replace("\"A\"", "\"C\""));
        assert_eq!(
            removed,
            "# Voyages\n# Jeux\n[[rule]]\ndomain = \"b.fr\"\ncategory = \"B\"\n"
        );
        assert!(with_change(content, 1, &matcher, None).is_err());
    }

    #[test]
    fn a_moved_rule_keeps_its_comment() {
        let line = "  category = \"Lot #2\"  # billets";

        assert_eq!(
            with_category(line, "Trajets").unwrap(),
            "  category = \"Trajets\"  # billets"
        );
    }

    #[test]
    fn requires_exactly_one_criterion() {
        assert!(parse("[[rule]]\ncategory = \"Voyage\"").is_err());
        assert!(
            parse("[[rule]]\ndomain = \"a.fr\"\nsender = \"b@a.fr\"\ncategory = \"V\"").is_err()
        );
    }
}
