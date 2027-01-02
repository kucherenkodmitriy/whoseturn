use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq)]
pub struct BlankCapability;

impl fmt::Display for BlankCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a capability must not be blank")
    }
}

/// Always trimmed, lowercased and non-blank: `parse` is the only way to build one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Capability(String);

impl Capability {
    pub fn parse(raw: &str) -> Result<Self, BlankCapability> {
        let name = raw.trim().to_lowercase();
        if name.is_empty() {
            return Err(BlankCapability);
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Capability {
    type Error = BlankCapability;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(&raw)
    }
}

impl From<Capability> for String {
    fn from(capability: Capability) -> Self {
        capability.0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CapabilitySet(BTreeSet<Capability>);

impl CapabilitySet {
    pub fn parse<S: AsRef<str>>(raw: &[S]) -> Result<Self, BlankCapability> {
        raw.iter()
            .map(|name| Capability::parse(name.as_ref()))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Capability> {
        self.0.iter()
    }

    pub fn missing_from(&self, has: &CapabilitySet) -> Vec<Capability> {
        self.0.difference(&has.0).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(set: &CapabilitySet) -> Vec<&str> {
        set.iter().map(Capability::as_str).collect()
    }

    #[test]
    fn a_capability_is_trimmed_and_lowercased() {
        assert_eq!(Capability::parse("  Rust ").unwrap().as_str(), "rust");
    }

    #[test]
    fn a_blank_capability_is_rejected() {
        assert_eq!(Capability::parse("   "), Err(BlankCapability));
    }

    #[test]
    fn a_set_dedupes_and_sorts() {
        let set = CapabilitySet::parse(&["  Rust ", "sql", "RUST", "Billing"]).unwrap();
        assert_eq!(names(&set), ["billing", "rust", "sql"]);
    }

    #[test]
    fn a_set_with_a_blank_entry_is_rejected() {
        assert_eq!(CapabilitySet::parse(&["rust", " "]), Err(BlankCapability));
    }

    #[test]
    fn missing_from_lists_only_what_the_other_set_lacks() {
        let required = CapabilitySet::parse(&["billing", "rust", "sql"]).unwrap();
        let has = CapabilitySet::parse(&["rust", "go"]).unwrap();
        assert_eq!(
            required.missing_from(&has),
            [
                Capability::parse("billing").unwrap(),
                Capability::parse("sql").unwrap()
            ]
        );
    }

    #[test]
    fn nothing_is_missing_when_nothing_is_required() {
        let has = CapabilitySet::parse(&["rust"]).unwrap();
        assert!(CapabilitySet::default().missing_from(&has).is_empty());
    }

    #[test]
    fn json_input_is_normalised_while_parsing() {
        let set: CapabilitySet = serde_json::from_str(r#"[" SQL", "sql", "Rust"]"#).unwrap();
        assert_eq!(serde_json::to_string(&set).unwrap(), r#"["rust","sql"]"#);
    }

    #[test]
    fn json_input_with_a_blank_capability_fails_to_parse() {
        let parsed = serde_json::from_str::<CapabilitySet>(r#"["rust", ""]"#);
        assert!(
            parsed
                .unwrap_err()
                .to_string()
                .contains("must not be blank")
        );
    }
}
