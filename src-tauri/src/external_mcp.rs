//! External MCP protocol policy. No listener is started by this module.
//! Tool advertisement and dispatch must use the same authorization predicate.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Preset { ReadOnly, TaskRunner, Orchestrator }

#[derive(Clone, Copy, Debug)]
pub(crate) struct Grants {
    pub preset: Preset,
    pub can_answer_questions: bool,
    pub can_resolve_approvals: bool,
    pub allow_permanent_rules: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Elevation { None, Question, Approval }

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tool {
    pub name: &'static str,
    pub minimum: Preset,
    pub mutating: bool,
    elevation: Elevation,
}

macro_rules! tool {
    ($name:literal, $preset:ident, $mutating:literal) => {
        Tool { name: $name, minimum: Preset::$preset, mutating: $mutating, elevation: Elevation::None }
    };
    ($name:literal, $elevation:ident) => {
        Tool { name: $name, minimum: Preset::ReadOnly, mutating: true, elevation: Elevation::$elevation }
    };
}

/// This explicit catalog is the authority for both listing and invoking tools.
pub(crate) const TOOLS: &[Tool] = &[
    tool!("monitter_list_projects", ReadOnly, false),
    tool!("monitter_get_project_overview", ReadOnly, false),
    tool!("monitter_list_agents", ReadOnly, false),
    tool!("monitter_list_tasks", ReadOnly, false),
    tool!("monitter_get_task", ReadOnly, false),
    tool!("monitter_get_task_messages", ReadOnly, false),
    tool!("monitter_create_task", TaskRunner, true),
    tool!("monitter_send_task_message", TaskRunner, true),
    tool!("monitter_wait_for_task", TaskRunner, false),
    tool!("monitter_cancel_task", TaskRunner, true),
    tool!("monitter_archive_task", TaskRunner, true),
    tool!("monitter_project_board_read", TaskRunner, false),
    tool!("monitter_project_board_post", TaskRunner, true),
    tool!("monitter_project_ideas_list", TaskRunner, false),
    tool!("monitter_project_ideas_read", TaskRunner, false),
    tool!("monitter_project_ideas_add", TaskRunner, true),
    tool!("monitter_project_ideas_update", TaskRunner, true),
    tool!("monitter_work_plan_list", TaskRunner, false),
    tool!("monitter_build_queue_list", TaskRunner, false),
    tool!("monitter_orchestrator_get", Orchestrator, false),
    tool!("monitter_orchestrator_configure", Orchestrator, true),
    tool!("monitter_orchestrator_control", Orchestrator, true),
    tool!("monitter_list_pending_interactions", ReadOnly, false),
    tool!("monitter_resolve_approval", Approval),
    tool!("monitter_answer_question", Question),
];

pub(crate) fn authorized_tool<'a>(grants: &Grants, name: &'a str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name && grants.preset >= tool.minimum && match tool.elevation {
        Elevation::None => true,
        Elevation::Question => grants.can_answer_questions,
        Elevation::Approval => grants.can_resolve_approvals,
    })
}

/// The permanent-rule flag cannot itself grant approval authority.
pub(crate) fn permits_approval(grants: &Grants, decision: &str) -> bool {
    grants.can_resolve_approvals && match decision {
        "approve_always" => grants.allow_permanent_rules,
        "approve_once" | "approve_session" | "deny" => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grants(preset: Preset) -> Grants { Grants { preset, can_answer_questions: false, can_resolve_approvals: false, allow_permanent_rules: false } }
    #[test]
    fn catalog_is_unique_and_group_boundaries_are_explicit() {
        let names: std::collections::HashSet<_> = TOOLS.iter().map(|t| t.name).collect();
        assert_eq!(TOOLS.len(), 25);
        assert_eq!(names.len(), TOOLS.len());
        let read = grants(Preset::ReadOnly);
        assert!(authorized_tool(&read, "monitter_list_projects").is_some());
        assert!(authorized_tool(&read, "monitter_project_ideas_list").is_none());
        assert!(authorized_tool(&grants(Preset::TaskRunner), "monitter_project_ideas_list").is_some());
        assert!(authorized_tool(&grants(Preset::TaskRunner), "monitter_orchestrator_get").is_none());
        assert!(authorized_tool(&read, "unknown").is_none());
    }
    #[test]
    fn elevations_and_permanent_rules_are_independent() {
        let mut g = grants(Preset::ReadOnly);
        g.allow_permanent_rules = true;
        assert!(!permits_approval(&g, "approve_always"));
        assert!(authorized_tool(&g, "monitter_resolve_approval").is_none());
        g.can_resolve_approvals = true;
        assert!(permits_approval(&g, "approve_always"));
        assert!(!permits_approval(&g, "arbitrary"));
        assert!(authorized_tool(&g, "monitter_answer_question").is_none());
    }
}
