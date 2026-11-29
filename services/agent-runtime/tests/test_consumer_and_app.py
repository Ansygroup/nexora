from __future__ import annotations

import json
import uuid

from fastapi.testclient import TestClient

from nexora_agents.config import Settings
from nexora_agents.consumer import MAX_DELIVERIES, Consumer
from nexora_agents.evals.cli import _path, check, load_cases
from nexora_agents.main import create_app
from nexora_agents.orchestrator.workflows import plan_for


def ev(topic: str, payload: dict | None = None) -> dict:
    return {
        "event_id": str(uuid.uuid4()),
        "topic": topic,
        "tenant_id": str(uuid.uuid4()),
        "aggregate_type": "x",
        "aggregate_id": str(uuid.uuid4()),
        "schema_version": 1,
        "payload": payload or {},
        "created_at": "2026-01-01T00:00:00Z",
    }


def test_workflows_are_deterministic() -> None:
    s = plan_for("analysis_job.audited", {"suggest_competitors": True})
    assert [(x.agent, x.skill, x.group) for x in s] == [
        ("research-specialist", "competitor-research", 0),
        ("business-director", "business-intelligence", 1),
    ]
    s = plan_for("analysis_job.audited", {"competitors": ["a"]})
    assert {x.group for x in s} == {0} and len(s) == 2  # BI + explain in parallel
    assert [x.skill for x in plan_for("plan.requested", {})] == [None, "technical-seo"]
    assert plan_for("lead.captured", {}) is None


def test_health_and_metrics() -> None:
    app = create_app(Settings.from_env({}))
    with TestClient(app) as c:
        r = c.get("/healthz")
        assert r.status_code == 200 and len(r.json()["skills"]) == 4
        m = c.get("/metrics").text
        assert "agent_runtime_skills_loaded 4" in m


def test_evals_helpers(registry) -> None:
    doc = {"insights": [{"area": "measurement", "evidence": ["e"]}], "summary": "ok"}
    assert _path(doc, "$.insights[0].evidence[0]") == ["e"]
    assert check({"type": "contains_any", "path": "$.insights[*].area", "values": ["measurement"]}, doc)
    assert not check({"type": "not_contains", "value": "ok"}, doc)
    for sid in registry.ids():
        assert load_cases(registry.resolve(sid)), sid


async def test_consumer_dedupe_ignore_and_dlq(redis_url: str) -> None:
    from redis.asyncio import Redis

    r = Redis.from_url(redis_url)
    stream = f"nexora:pytest:{uuid.uuid4().hex}"
    seen: list[str] = []
    poison: set[str] = set()

    async def dispatch(e: dict) -> None:
        if e["event_id"] in poison:
            raise RuntimeError("boom")
        seen.append(e["event_id"])

    c = Consumer(r, stream, "agent-runtime", "c1", dispatch, claim_idle_ms=0, block_ms=10)
    await c.ensure_group()
    await c.ensure_group()  # idempotent
    good, bad, other = ev("plan.requested"), ev("site_draft.requested"), ev("lead.captured")
    poison.add(bad["event_id"])
    for e in (good, good, bad, other):  # `good` delivered twice (at-least-once)
        await r.xadd(stream, {"event": json.dumps(e)})
    for _ in range(MAX_DELIVERIES + 2):
        await c.run_once()
    assert seen == [good["event_id"]]
    assert c.stats.duplicates == 1 and c.stats.ignored == 1 and c.stats.dead_lettered == 1
    dlq = await r.xrange(c.dlq)
    assert len(dlq) == 1 and json.loads(dlq[0][1][b"event"])["event_id"] == bad["event_id"]
    assert (await r.xpending(stream, "agent-runtime"))["pending"] == 0
    await r.delete(stream, c.dlq, f"agent-runtime:seen:{good['event_id']}")
    await r.aclose()
