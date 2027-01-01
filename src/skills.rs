use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
pub struct BlankSkill;

/// Blank skills are errors: a typo must not become "needs nothing".
pub fn normalize(raw: &[String]) -> Result<Vec<String>, BlankSkill> {
    let mut unique = BTreeSet::new();
    for skill in raw {
        let skill = skill.trim().to_lowercase();
        if skill.is_empty() {
            return Err(BlankSkill);
        }
        unique.insert(skill);
    }
    Ok(unique.into_iter().collect())
}

pub fn missing(required: &[String], has: &[String]) -> Vec<String> {
    required
        .iter()
        .filter(|skill| !has.contains(skill))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn normalize_trims_lowercases_dedupes_and_sorts() {
        let raw = strings(&["  Rust ", "sql", "RUST", "Billing"]);
        assert_eq!(normalize(&raw), Ok(strings(&["billing", "rust", "sql"])));
    }

    #[test]
    fn normalize_accepts_no_skills() {
        assert_eq!(normalize(&[]), Ok(vec![]));
    }

    #[test]
    fn normalize_rejects_a_blank_skill() {
        assert_eq!(normalize(&strings(&["rust", "   "])), Err(BlankSkill));
    }

    #[test]
    fn missing_lists_only_what_the_agent_lacks() {
        let required = strings(&["billing", "rust", "sql"]);
        let has = strings(&["rust", "go"]);
        assert_eq!(missing(&required, &has), strings(&["billing", "sql"]));
    }

    #[test]
    fn nothing_is_missing_when_nothing_is_required() {
        assert!(missing(&[], &strings(&["rust"])).is_empty());
    }
}
