//! Pure candidate selection: no database access.

use serde::{Deserialize, Serialize};

use crate::capabilities::{Capability, CapabilitySet};

#[derive(Debug, Clone)]
pub struct AssigneeSnapshot {
    pub id: i64,
    pub name: String,
    pub capabilities: CapabilitySet,
    pub capacity: i32,
    pub available: bool,
    pub active: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Rejection {
    Unavailable,
    MissingCapabilities { missing: Vec<Capability> },
    AtCapacity,
}

/// Copies assignee fields: the assignee row can change after the decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub assignee_id: i64,
    pub name: String,
    pub capabilities: CapabilitySet,
    pub active: i64,
    pub capacity: i32,
    pub eligible: bool,
    pub reasons: Vec<Rejection>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RotationState {
    pub last_assignee_id: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Pick {
    pub assignee_id: i64,
    pub reason: String,
}

#[derive(Debug)]
pub struct Selection {
    pub chosen: Option<i64>,
    pub reason: String,
    pub candidates: Vec<Candidate>,
}

pub trait Strategy: Send + Sync {
    fn name(&self) -> &'static str;

    /// `eligible` is non-empty and sorted by assignee id.
    fn pick(&self, eligible: &[&AssigneeSnapshot], rotation: RotationState) -> Pick;

    fn moves_rotation(&self) -> bool {
        false
    }
}

pub struct RoundRobin;

impl Strategy for RoundRobin {
    fn name(&self) -> &'static str {
        "round_robin"
    }

    fn pick(&self, eligible: &[&AssigneeSnapshot], rotation: RotationState) -> Pick {
        let lowest = eligible[0].id;
        let Some(last) = rotation.last_assignee_id else {
            return Pick {
                assignee_id: lowest,
                reason: "no assignee was chosen before, so the lowest eligible id goes first"
                    .into(),
            };
        };
        match eligible.iter().find(|assignee| assignee.id > last) {
            Some(next) => Pick {
                assignee_id: next.id,
                reason: format!("next eligible id after the last chosen assignee {last}"),
            },
            None => Pick {
                assignee_id: lowest,
                reason: format!(
                    "no eligible id above the last chosen assignee {last}, so the rotation wrapped to the lowest"
                ),
            },
        }
    }

    fn moves_rotation(&self) -> bool {
        true
    }
}

pub fn by_name(name: &str) -> Option<&'static dyn Strategy> {
    match name {
        "round_robin" => Some(&RoundRobin),
        _ => None,
    }
}

fn rejections(
    required_capabilities: &CapabilitySet,
    assignee: &AssigneeSnapshot,
) -> Vec<Rejection> {
    let mut reasons = Vec::new();
    if !assignee.available {
        reasons.push(Rejection::Unavailable);
    }
    let missing = required_capabilities.missing_from(&assignee.capabilities);
    if !missing.is_empty() {
        reasons.push(Rejection::MissingCapabilities { missing });
    }
    if assignee.active >= i64::from(assignee.capacity) {
        reasons.push(Rejection::AtCapacity);
    }
    reasons
}

pub fn decide(
    strategy: &dyn Strategy,
    required_capabilities: &CapabilitySet,
    assignees: &[AssigneeSnapshot],
    rotation: RotationState,
) -> Selection {
    let mut assignees: Vec<&AssigneeSnapshot> = assignees.iter().collect();
    assignees.sort_by_key(|assignee| assignee.id);

    let candidates: Vec<Candidate> = assignees
        .iter()
        .map(|assignee| {
            let reasons = rejections(required_capabilities, assignee);
            Candidate {
                assignee_id: assignee.id,
                name: assignee.name.clone(),
                capabilities: assignee.capabilities.clone(),
                active: assignee.active,
                capacity: assignee.capacity,
                eligible: reasons.is_empty(),
                reasons,
            }
        })
        .collect();

    let eligible: Vec<&AssigneeSnapshot> = assignees
        .iter()
        .zip(&candidates)
        .filter(|(_, candidate)| candidate.eligible)
        .map(|(assignee, _)| *assignee)
        .collect();

    if eligible.is_empty() {
        return Selection {
            chosen: None,
            reason: "no assignee is available with all required capabilities and free capacity"
                .into(),
            candidates,
        };
    }
    let pick = strategy.pick(&eligible, rotation);
    Selection {
        chosen: Some(pick.assignee_id),
        reason: pick.reason,
        candidates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assignee(id: i64, capabilities: &[&str], active: i64, capacity: i32) -> AssigneeSnapshot {
        AssigneeSnapshot {
            id,
            name: format!("assignee-{id}"),
            capabilities: required(capabilities),
            capacity,
            available: true,
            active,
        }
    }

    fn required(capabilities: &[&str]) -> CapabilitySet {
        CapabilitySet::parse(capabilities).unwrap()
    }

    fn after(last_assignee_id: i64) -> RotationState {
        RotationState {
            last_assignee_id: Some(last_assignee_id),
        }
    }

    fn reasons_of(selection: &Selection, assignee_id: i64) -> &[Rejection] {
        let candidate = selection
            .candidates
            .iter()
            .find(|candidate| candidate.assignee_id == assignee_id)
            .expect("assignee is among the candidates");
        &candidate.reasons
    }

    #[test]
    fn every_failed_check_is_recorded_not_just_the_first() {
        let mut busy_and_away = assignee(1, &["sql"], 2, 2);
        busy_and_away.available = false;

        let selection = decide(
            &RoundRobin,
            &required(&["rust", "sql"]),
            &[busy_and_away],
            RotationState::default(),
        );

        assert_eq!(selection.chosen, None);
        assert_eq!(
            reasons_of(&selection, 1),
            [
                Rejection::Unavailable,
                Rejection::MissingCapabilities {
                    missing: vec![Capability::parse("rust").unwrap()],
                },
                Rejection::AtCapacity,
            ]
        );
    }

    #[test]
    fn an_item_without_required_capabilities_can_go_to_any_assignee() {
        let selection = decide(
            &RoundRobin,
            &required(&[]),
            &[assignee(1, &[], 0, 1)],
            RotationState::default(),
        );
        assert_eq!(selection.chosen, Some(1));
    }

    #[test]
    fn the_last_free_slot_is_usable_and_a_full_assignee_is_not() {
        let assignees = [assignee(1, &[], 2, 2), assignee(2, &[], 1, 2)];
        let selection = decide(
            &RoundRobin,
            &required(&[]),
            &assignees,
            RotationState::default(),
        );

        assert_eq!(selection.chosen, Some(2));
        assert_eq!(reasons_of(&selection, 1), [Rejection::AtCapacity]);
        assert!(reasons_of(&selection, 2).is_empty());
    }

    #[test]
    fn candidates_are_listed_by_assignee_id_whatever_the_input_order() {
        let assignees = [
            assignee(3, &[], 0, 1),
            assignee(1, &[], 0, 1),
            assignee(2, &[], 0, 1),
        ];
        let selection = decide(
            &RoundRobin,
            &required(&[]),
            &assignees,
            RotationState::default(),
        );

        let ids: Vec<i64> = selection.candidates.iter().map(|c| c.assignee_id).collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn round_robin_starts_with_the_lowest_id() {
        let assignees = [assignee(2, &[], 0, 1), assignee(5, &[], 0, 1)];
        let selection = decide(
            &RoundRobin,
            &required(&[]),
            &assignees,
            RotationState::default(),
        );
        assert_eq!(selection.chosen, Some(2));
    }

    #[test]
    fn round_robin_takes_the_next_id_after_the_last_chosen() {
        let assignees = [
            assignee(1, &[], 0, 1),
            assignee(2, &[], 0, 1),
            assignee(3, &[], 0, 1),
        ];
        let selection = decide(&RoundRobin, &required(&[]), &assignees, after(2));
        assert_eq!(selection.chosen, Some(3));
    }

    #[test]
    fn round_robin_wraps_around_after_the_highest_id() {
        let assignees = [
            assignee(1, &[], 0, 1),
            assignee(2, &[], 0, 1),
            assignee(3, &[], 0, 1),
        ];
        let selection = decide(&RoundRobin, &required(&[]), &assignees, after(3));
        assert_eq!(selection.chosen, Some(1));
        assert!(selection.reason.contains("wrapped"));
    }

    #[test]
    fn round_robin_skips_assignees_that_are_not_eligible() {
        let assignees = [
            assignee(1, &["rust"], 0, 1),
            assignee(2, &[], 0, 1),
            assignee(3, &["rust"], 0, 1),
        ];
        let selection = decide(&RoundRobin, &required(&["rust"]), &assignees, after(1));
        assert_eq!(selection.chosen, Some(3));
    }

    #[test]
    fn round_robin_copes_with_a_last_chosen_assignee_that_no_longer_qualifies() {
        let assignees = [
            assignee(1, &[], 0, 1),
            assignee(2, &[], 1, 1),
            assignee(3, &[], 0, 1),
        ];
        let selection = decide(&RoundRobin, &required(&[]), &assignees, after(2));
        assert_eq!(selection.chosen, Some(3));
    }

    #[test]
    fn only_round_robin_is_known_by_name_so_far() {
        assert_eq!(
            by_name("round_robin").map(|s| s.name()),
            Some("round_robin")
        );
        assert!(by_name("least_loaded").is_none());
        assert!(RoundRobin.moves_rotation());
    }

    #[test]
    fn a_candidate_is_stored_as_flat_json_with_reason_codes() {
        let mut away = assignee(7, &["sql"], 0, 2);
        away.available = false;
        let selection = decide(
            &RoundRobin,
            &required(&["rust"]),
            &[away],
            RotationState::default(),
        );

        let stored = serde_json::to_value(&selection.candidates[0]).unwrap();
        assert_eq!(
            stored,
            serde_json::json!({
                "assignee_id": 7,
                "name": "assignee-7",
                "capabilities": ["sql"],
                "active": 0,
                "capacity": 2,
                "eligible": false,
                "reasons": [
                    {"code": "unavailable"},
                    {"code": "missing_capabilities", "missing": ["rust"]}
                ]
            })
        );
    }
}
