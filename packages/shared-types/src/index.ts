// Contract enums mirrored from schemas/*.json and crates/nexora-types (checked by contracts.test.ts).
export const TOOLS = [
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
] as const;
export type Tool = (typeof TOOLS)[number];

export const AGENTS = [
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
] as const;
export type Agent = (typeof AGENTS)[number];

export const APPROVAL_ACTIONS = ["publish_site", "send_campaign", "publish_content", "change_brand", "launch_ads", "edit_production"] as const;
export type ApprovalAction = (typeof APPROVAL_ACTIONS)[number];

export type Locale = "ar" | "en";
export type Role = "owner" | "admin" | "member" | "viewer";

export interface EventEnvelope {
  event_id: string;
  topic: string;
  tenant_id: string | null;
  aggregate_type: string;
  aggregate_id: string;
  schema_version: number;
  payload: unknown;
  created_at: string;
}
