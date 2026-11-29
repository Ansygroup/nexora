from __future__ import annotations

import pytest

from nexora_agents.agents.base import load_agents
from nexora_agents.llm.providers.fake import example_for
from nexora_agents.skills.registry import SkillError, SkillRegistry, parse_skill_md
from nexora_agents.skills.runner import validation_errors

V1_SKILLS = ["business-intelligence", "competitor-research", "technical-seo", "website-design"]


def test_registry_loads_the_four_v1_skills(registry: SkillRegistry) -> None:
    assert registry.ids() == V1_SKILLS
    bi = registry.resolve("business-intelligence@^1")
    assert bi.version == "1.0.0"
    assert bi.tier == "standard"
    assert registry.resolve("business-intelligence@1.0.0") is bi
    with pytest.raises(SkillError):
        registry.resolve("business-intelligence@^2")
    with pytest.raises(SkillError):
        registry.resolve("nope")


def test_skill_tools_are_gateway_tools_and_owners_exist(
    registry: SkillRegistry, tool_enum: list[str], settings
) -> None:
    agents = load_agents(settings.agents_dir)
    for sid in registry.ids():
        s = registry.resolve(sid)
        assert set(s.tools) <= set(tool_enum), (sid, s.tools)
        assert s.owner_agent in agents, (sid, s.owner_agent)
        assert any(ref.startswith(sid + "@") for ref in agents[s.owner_agent].skills), (sid, s.owner_agent)
        assert s.evals_file is not None


def test_skill_schemas_are_self_consistent(registry: SkillRegistry) -> None:
    for sid in registry.ids():
        s = registry.resolve(sid)
        doc = example_for(s.output_schema)
        assert validation_errors(s.output_schema, doc) == [], sid


def test_agents_hierarchy_matches_blueprint(settings) -> None:
    a = load_agents(settings.agents_dir)
    assert a["orchestrator"].can_spawn("business-director")
    assert a["business-director"].may_spawn == ("research-specialist",)
    assert not a["research-specialist"].may_spawn
    assert a["creative-director"].autonomy_level == 2


def test_frontmatter_errors() -> None:
    with pytest.raises(SkillError):
        parse_skill_md("# no frontmatter")
    meta, body = parse_skill_md("---\nid: x\n---\nbody")
    assert meta == {"id": "x"} and body == "body"
