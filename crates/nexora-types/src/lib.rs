//! Shared contract types (02 §3 / schemas/). Source of truth for enum values used by core-api;
//! packages/shared-types and agent-runtime mirror these (checked in CI by tools/check-contracts.py).
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// tool-call.schema.json#/properties/tool/enum
pub const TOOLS: &[&str] = &[
    "web.fetch_page",
    "web.fetch_robots_sitemap",
    "audit.analyze_page",
    "audit.compare",
    "data.read",
    "report.save",
    "plan.save",
    "site.save_draft",
    "site.build_preview",
    "qa.check_site",
    "approval.request",
    "llm.complete",
];

/// agent-task.schema.json#/properties/agent/enum
pub const AGENTS: &[&str] = &[
    "orchestrator",
    "business-director",
    "creative-director",
    "growth-director",
    "revenue-director",
    "operations-director",
    "quality-director",
    "research-specialist",
    "seo-specialist",
    "copywriting-specialist",
    "uiux-specialist",
    "qa-specialist",
];

/// approvals.action CHECK / agent-result approval_requests[].action
pub const APPROVAL_ACTIONS: &[&str] = &[
    "publish_site",
    "send_campaign",
    "publish_content",
    "change_brand",
    "launch_ads",
    "edit_production",
];
pub const APPROVAL_SUBJECT_TYPES: &[&str] = &["site_draft", "plan", "content", "campaign"];

/// Problem.code values (02 §9).
pub const ERROR_CODES: &[&str] = &[
    "validation_failed",
    "unauthenticated",
    "forbidden",
    "not_found",
    "conflict",
    "approval_digest_mismatch",
    "fetch_failed",
    "approval_required",
    "plan_limit_reached",
    "rate_limited",
    "budget_exceeded",
    "internal",
];

/// Event envelope in the Redis Stream (02 §7).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EventEnvelope {
    pub event_id: Uuid,
    pub topic: String,
    pub tenant_id: Option<Uuid>,
    pub aggregate_type: String,
    pub aggregate_id: Uuid,
    pub schema_version: i16,
    pub payload: serde_json::Value,
    pub created_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn envelope_roundtrip() {
        let e = EventEnvelope {
            event_id: Uuid::nil(),
            topic: "approval.decided".into(),
            tenant_id: None,
            aggregate_type: "approval".into(),
            aggregate_id: Uuid::nil(),
            schema_version: 1,
            payload: serde_json::json!({"a": 1}),
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<EventEnvelope>(&s).unwrap(), e);
        assert_eq!(TOOLS.len(), 12);
    }
}
