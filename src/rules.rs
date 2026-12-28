use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use domain::{Category, Matcher, Rule, RuleSet};
use serde::Deserialize;

#[derive(Deserialize)]
struct RulesFile {
    #[serde(default, rename = "rule")]
    rules: Vec<RuleEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleEntry {
    sender: Option<String>,
    sender_name: Option<String>,
    domain: Option<String>,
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
    fn requires_exactly_one_criterion() {
        assert!(parse("[[rule]]\ncategory = \"Voyage\"").is_err());
        assert!(
            parse("[[rule]]\ndomain = \"a.fr\"\nsender = \"b@a.fr\"\ncategory = \"V\"").is_err()
        );
    }
}
