"""Deterministic orchestrator workflows (05 §2). v1 is a state machine, not an LLM.

Phase 0 ships the workflow *plans* (which agent/skill runs, in which order/parallel group) and
the dispatch table; executing them against real jobs needs the Phase 1 producers
(analysis_job.audited etc.) and the savers in core.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True)
class Step:
    agent: str
    skill: str | None  # None = deterministic tool (e.g. qa.check_site)
    group: int  # steps with the same group run in parallel; groups run in order
    params: tuple[tuple[str, Any], ...] = ()


def analysis_job_audited(payload: dict[str, Any]) -> list[Step]:
    steps: list[Step] = []
    group = 0
    if payload.get("suggest_competitors") and not payload.get("competitors"):
        steps.append(Step("research-specialist", "competitor-research", group, (("mode", "suggest"),)))
        group += 1
    steps.append(Step("business-director", "business-intelligence", group))
    if payload.get("competitors"):
        steps.append(Step("research-specialist", "competitor-research", group, (("mode", "explain"),)))
    return steps


def plan_requested(payload: dict[str, Any]) -> list[Step]:
    return [Step("growth-director", None, 0), Step("seo-specialist", "technical-seo", 1)]


def site_draft_requested(payload: dict[str, Any]) -> list[Step]:
    return [Step("creative-director", "website-design", 0), Step("quality-director", None, 1)]


WORKFLOWS = {
    "analysis_job.audited": analysis_job_audited,
    "plan.requested": plan_requested,
    "site_draft.requested": site_draft_requested,
}


def plan_for(topic: str, payload: dict[str, Any]) -> list[Step] | None:
    wf = WORKFLOWS.get(topic)
    return wf(payload) if wf else None
