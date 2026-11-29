from __future__ import annotations

import json
import os
from pathlib import Path

import pytest

from nexora_agents.config import Settings
from nexora_agents.skills.registry import SkillRegistry

ROOT = Path(__file__).resolve().parents[3]


@pytest.fixture(scope="session")
def settings() -> Settings:
    return Settings.from_env({})


@pytest.fixture(scope="session")
def registry(settings: Settings) -> SkillRegistry:
    return SkillRegistry.load(settings.skills_dir)


@pytest.fixture(scope="session")
def tool_enum() -> list[str]:
    s = json.loads((ROOT / "schemas" / "tool-call.schema.json").read_text())
    return s["properties"]["tool"]["enum"]


@pytest.fixture
def redis_url() -> str:
    url = os.environ.get("NEXORA_TEST_REDIS_URL")
    if not url:
        pytest.skip("NEXORA_TEST_REDIS_URL not set")
    return url


def make_task(skill, input_doc: dict | None = None, **over) -> dict:
    t = {
        "task_id": "01929000-0000-7000-8000-000000000001",
        "tenant_id": "01929000-0000-7000-8000-000000000002",
        "correlation_id": "01929000-0000-7000-8000-000000000003",
        "agent": skill.owner_agent,
        "skill": skill.id,
        "skill_version": skill.version,
        "goal": "test",
        "input": input_doc if input_doc is not None else {},
        "budget": {"max_cost_usd_micros": 100000, "max_tool_calls": 10, "deadline_at": "2100-01-01T00:00:00Z"},
        "autonomy_level": 1,
        "created_at": "2026-01-01T00:00:00Z",
    }
    t.update(over)
    return t
