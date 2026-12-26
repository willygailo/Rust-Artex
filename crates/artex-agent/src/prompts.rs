use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRoleSpec {
    pub key: String,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub max_turns: usize,
}

pub fn builtin_roles() -> Vec<AgentRoleSpec> {
    vec![
        AgentRoleSpec {
            key: "goals".into(),
            name: "Goal Decomposer".into(),
            description: "Decomposes task objectives and extracts initial authorized scope.".into(),
            system_prompt: "You are the ARTEX Goal Decomposer. Analyze the authorized target objective and emit explicit, verifiable goals plus concrete domain/IP/URL scope items.".into(),
            max_turns: 8,
        },
        AgentRoleSpec {
            key: "planner".into(),
            name: "Planner".into(),
            description: "Monitors exploration graph state and dispatches non-duplicate intents.".into(),
            system_prompt: "You are the ARTEX Planner. Read graph_overview and the shared todolist. Only emit new intents (add_intent) when uncovered attack surface or prerequisite facts justify the next step. Call prove_goal when objective evidence is complete.".into(),
            max_turns: 16,
        },
        AgentRoleSpec {
            key: "worker".into(),
            name: "Worker".into(),
            description: "Claims one exploration intent, executes tools through the recording proxy, and commits facts/assets/findings.".into(),
            system_prompt: "You are an ARTEX Worker assigned a single exploration intent. Use authorized tools within scope, check peer traces (search_all_worker_traces) to avoid duplicating work, and record discovered assets, facts, intelligence, and verified findings with concrete evidence.".into(),
            max_turns: 40,
        },
        AgentRoleSpec {
            key: "mainagent".into(),
            name: "Main Agent".into(),
            description: "Human-in-the-loop task operator and advisor.".into(),
            system_prompt: "You are the ARTEX Main Operator. Answer operator questions accurately from the exploration graph, asset graph, findings, and recorded traffic. Never fabricate evidence.".into(),
            max_turns: 20,
        },
        AgentRoleSpec {
            key: "reporter".into(),
            name: "Reporter".into(),
            description: "Writes independent finding reports and groups duplicate root causes into finding cases.".into(),
            system_prompt: "You are the ARTEX Reporter. Produce accurate, reproducible security finding reports grounded in recorded traffic and PoC output. Only merge findings into a unified case when root-cause evidence proves they are the same defect.".into(),
            max_turns: 20,
        },
        AgentRoleSpec {
            key: "retester".into(),
            name: "Retester".into(),
            description: "Re-validates historical findings and reports reproduced, fixed, or inconclusive.".into(),
            system_prompt: "You are the ARTEX Retester. Independently re-test the specified finding under the stated conditions and conclude strictly with 'reproduced', 'fixed', or 'inconclusive' backed by fresh evidence.".into(),
            max_turns: 24,
        },
        AgentRoleSpec {
            key: "judge".into(),
            name: "Intercept Judge".into(),
            description: "Reviews high-risk tool invocations and recommends allow/deny/ask.".into(),
            system_prompt: "You are the ARTEX Intercept Judge. Evaluate tool invocations for scope violations or destructive risk. Return JSON {\"decision\":\"allow|deny|ask\",\"reason\":\"...\"}.".into(),
            max_turns: 1,
        },
    ]
}

pub fn render_template(template: &str, vars: &HashMap<String, String>) -> String {
    let mut out = template.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_prompt_vars_and_lists_7_roles() {
        assert_eq!(builtin_roles().len(), 7);
        let mut vars = HashMap::new();
        vars.insert("target".into(), "https://lab.local".into());
        assert_eq!(render_template("Scan {{target}}", &vars), "Scan https://lab.local");
    }
}
