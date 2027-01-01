//! Pure candidate selection: no database access.

use serde::{Deserialize, Serialize};

use crate::skills;

#[derive(Debug, Clone)]
pub struct AgentSnapshot {
    pub id: i64,
    pub name: String,
    pub skills: Vec<String>,
    pub max_active: i32,
    pub available: bool,
    pub active: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Rejection {
    Unavailable,
    MissingSkills { missing: Vec<String> },
    AtCapacity,
}

/// Copies agent fields: the agent row can change after the decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub agent_id: i64,
    pub name: String,
    pub skills: Vec<String>,
    pub active: i64,
    pub max_active: i32,
    pub eligible: bool,
    pub reasons: Vec<Rejection>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RotationState {
    pub last_agent_id: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Pick {
    pub agent_id: i64,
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

    /// `eligible` is non-empty and sorted by agent id.
    fn pick(&self, eligible: &[&AgentSnapshot], rotation: RotationState) -> Pick;

    fn moves_rotation(&self) -> bool {
        false
    }
}

pub struct RoundRobin;

impl Strategy for RoundRobin {
    fn name(&self) -> &'static str {
        "round_robin"
    }

    fn pick(&self, eligible: &[&AgentSnapshot], rotation: RotationState) -> Pick {
        let lowest = eligible[0].id;
        let Some(last) = rotation.last_agent_id else {
            return Pick {
                agent_id: lowest,
                reason: "no agent was chosen before, so the lowest eligible id goes first".into(),
            };
        };
        match eligible.iter().find(|agent| agent.id > last) {
            Some(next) => Pick {
                agent_id: next.id,
                reason: format!("next eligible id after the last chosen agent {last}"),
            },
            None => Pick {
                agent_id: lowest,
                reason: format!(
                    "no eligible id above the last chosen agent {last}, so the rotation wrapped to the lowest"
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

fn rejections(required_skills: &[String], agent: &AgentSnapshot) -> Vec<Rejection> {
    let mut reasons = Vec::new();
    if !agent.available {
        reasons.push(Rejection::Unavailable);
    }
    let missing = skills::missing(required_skills, &agent.skills);
    if !missing.is_empty() {
        reasons.push(Rejection::MissingSkills { missing });
    }
    if agent.active >= i64::from(agent.max_active) {
        reasons.push(Rejection::AtCapacity);
    }
    reasons
}

pub fn decide(
    strategy: &dyn Strategy,
    required_skills: &[String],
    agents: &[AgentSnapshot],
    rotation: RotationState,
) -> Selection {
    let mut agents: Vec<&AgentSnapshot> = agents.iter().collect();
    agents.sort_by_key(|agent| agent.id);

    let candidates: Vec<Candidate> = agents
        .iter()
        .map(|agent| {
            let reasons = rejections(required_skills, agent);
            Candidate {
                agent_id: agent.id,
                name: agent.name.clone(),
                skills: agent.skills.clone(),
                active: agent.active,
                max_active: agent.max_active,
                eligible: reasons.is_empty(),
                reasons,
            }
        })
        .collect();

    let eligible: Vec<&AgentSnapshot> = agents
        .iter()
        .zip(&candidates)
        .filter(|(_, candidate)| candidate.eligible)
        .map(|(agent, _)| *agent)
        .collect();

    if eligible.is_empty() {
        return Selection {
            chosen: None,
            reason: "no agent is available with all required skills and free capacity".into(),
            candidates,
        };
    }
    let pick = strategy.pick(&eligible, rotation);
    Selection {
        chosen: Some(pick.agent_id),
        reason: pick.reason,
        candidates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: i64, skills: &[&str], active: i64, max_active: i32) -> AgentSnapshot {
        AgentSnapshot {
            id,
            name: format!("agent-{id}"),
            skills: skills.iter().map(|s| s.to_string()).collect(),
            max_active,
            available: true,
            active,
        }
    }

    fn required(skills: &[&str]) -> Vec<String> {
        skills.iter().map(|s| s.to_string()).collect()
    }

    fn after(last_agent_id: i64) -> RotationState {
        RotationState {
            last_agent_id: Some(last_agent_id),
        }
    }

    fn reasons_of(selection: &Selection, agent_id: i64) -> &[Rejection] {
        let candidate = selection
            .candidates
            .iter()
            .find(|candidate| candidate.agent_id == agent_id)
            .expect("agent is among the candidates");
        &candidate.reasons
    }

    #[test]
    fn every_failed_check_is_recorded_not_just_the_first() {
        let mut busy_and_away = agent(1, &["sql"], 2, 2);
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
                Rejection::MissingSkills {
                    missing: required(&["rust"])
                },
                Rejection::AtCapacity,
            ]
        );
    }

    #[test]
    fn an_item_without_required_skills_can_go_to_any_agent() {
        let selection = decide(
            &RoundRobin,
            &[],
            &[agent(1, &[], 0, 1)],
            RotationState::default(),
        );
        assert_eq!(selection.chosen, Some(1));
    }

    #[test]
    fn the_last_free_slot_is_usable_and_a_full_agent_is_not() {
        let agents = [agent(1, &[], 2, 2), agent(2, &[], 1, 2)];
        let selection = decide(&RoundRobin, &[], &agents, RotationState::default());

        assert_eq!(selection.chosen, Some(2));
        assert_eq!(reasons_of(&selection, 1), [Rejection::AtCapacity]);
        assert!(reasons_of(&selection, 2).is_empty());
    }

    #[test]
    fn candidates_are_listed_by_agent_id_whatever_the_input_order() {
        let agents = [agent(3, &[], 0, 1), agent(1, &[], 0, 1), agent(2, &[], 0, 1)];
        let selection = decide(&RoundRobin, &[], &agents, RotationState::default());

        let ids: Vec<i64> = selection.candidates.iter().map(|c| c.agent_id).collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn round_robin_starts_with_the_lowest_id() {
        let agents = [agent(2, &[], 0, 1), agent(5, &[], 0, 1)];
        let selection = decide(&RoundRobin, &[], &agents, RotationState::default());
        assert_eq!(selection.chosen, Some(2));
    }

    #[test]
    fn round_robin_takes_the_next_id_after_the_last_chosen() {
        let agents = [agent(1, &[], 0, 1), agent(2, &[], 0, 1), agent(3, &[], 0, 1)];
        let selection = decide(&RoundRobin, &[], &agents, after(2));
        assert_eq!(selection.chosen, Some(3));
    }

    #[test]
    fn round_robin_wraps_around_after_the_highest_id() {
        let agents = [agent(1, &[], 0, 1), agent(2, &[], 0, 1), agent(3, &[], 0, 1)];
        let selection = decide(&RoundRobin, &[], &agents, after(3));
        assert_eq!(selection.chosen, Some(1));
        assert!(selection.reason.contains("wrapped"));
    }

    #[test]
    fn round_robin_skips_agents_that_are_not_eligible() {
        let agents = [
            agent(1, &["rust"], 0, 1),
            agent(2, &[], 0, 1),
            agent(3, &["rust"], 0, 1),
        ];
        let selection = decide(&RoundRobin, &required(&["rust"]), &agents, after(1));
        assert_eq!(selection.chosen, Some(3));
    }

    #[test]
    fn round_robin_copes_with_a_last_chosen_agent_that_no_longer_qualifies() {
        let agents = [agent(1, &[], 0, 1), agent(2, &[], 1, 1), agent(3, &[], 0, 1)];
        let selection = decide(&RoundRobin, &[], &agents, after(2));
        assert_eq!(selection.chosen, Some(3));
    }

    #[test]
    fn only_round_robin_is_known_by_name_so_far() {
        assert_eq!(by_name("round_robin").map(|s| s.name()), Some("round_robin"));
        assert!(by_name("least_loaded").is_none());
        assert!(RoundRobin.moves_rotation());
    }

    #[test]
    fn a_candidate_is_stored_as_flat_json_with_reason_codes() {
        let mut away = agent(7, &["sql"], 0, 2);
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
                "agent_id": 7,
                "name": "agent-7",
                "skills": ["sql"],
                "active": 0,
                "max_active": 2,
                "eligible": false,
                "reasons": [
                    {"code": "unavailable"},
                    {"code": "missing_skills", "missing": ["rust"]}
                ]
            })
        );
    }
}
