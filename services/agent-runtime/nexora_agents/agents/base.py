"""Agent definitions from agents/<name>/agent.yaml (05 §1). Thin: an agent = metadata + its skill."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from typing import Any

import yaml


@dataclass(frozen=True)
class AgentDef:
    name: str
    version: str
    role: str
    skills: tuple[str, ...]
    may_spawn: tuple[str, ...]
    default_budget: dict[str, Any]
    autonomy_level: int

    def can_spawn(self, child: str) -> bool:
        return child in self.may_spawn


def load_agents(agents_dir: Path) -> dict[str, AgentDef]:
    out: dict[str, AgentDef] = {}
    for p in sorted(agents_dir.glob("*/agent.yaml")):
        y = yaml.safe_load(p.read_text(encoding="utf-8")) or {}
        a = AgentDef(
            name=y["name"],
            version=str(y["version"]),
            role=y.get("role", ""),
            skills=tuple(y.get("skills") or ()),
            may_spawn=tuple(y.get("may_spawn") or ()),
            default_budget=dict(y.get("default_budget") or {}),
            autonomy_level=int(y.get("autonomy_level", 1)),
        )
        if a.name in out:
            raise ValueError(f"duplicate agent {a.name}")
        out[a.name] = a
    return out
