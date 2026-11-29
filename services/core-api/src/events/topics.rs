//! Topics in v1 (02 §7). Only the ones produced by Phase 0 code are emitted today;
//! the rest are declared so names stay consistent with the blueprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    ProjectCreated,
    AnalysisJobRequested,
    AnalysisJobAudited,
    AnalysisJobCompleted,
    AnalysisJobFailed,
    ReportCreated,
    PlanRequested,
    PlanReady,
    SiteDraftRequested,
    SiteDraftReady,
    ApprovalRequested,
    ApprovalDecided,
    ApprovalExpired,
    PublicationLive,
    PublicationFailed,
    LeadCaptured,
    AgentRunFinished,
}

impl Topic {
    pub fn as_str(&self) -> &'static str {
        match self {
            Topic::ProjectCreated => "project.created",
            Topic::AnalysisJobRequested => "analysis_job.requested",
            Topic::AnalysisJobAudited => "analysis_job.audited",
            Topic::AnalysisJobCompleted => "analysis_job.completed",
            Topic::AnalysisJobFailed => "analysis_job.failed",
            Topic::ReportCreated => "report.created",
            Topic::PlanRequested => "plan.requested",
            Topic::PlanReady => "plan.ready",
            Topic::SiteDraftRequested => "site_draft.requested",
            Topic::SiteDraftReady => "site_draft.ready",
            Topic::ApprovalRequested => "approval.requested",
            Topic::ApprovalDecided => "approval.decided",
            Topic::ApprovalExpired => "approval.expired",
            Topic::PublicationLive => "publication.live",
            Topic::PublicationFailed => "publication.failed",
            Topic::LeadCaptured => "lead.captured",
            Topic::AgentRunFinished => "agent_run.finished",
        }
    }
}
