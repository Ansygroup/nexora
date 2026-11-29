"""Skill registry: loads skills/<id>/SKILL.md (+ schema.json, evals.jsonl); resolves `id@^1`."""

from __future__ import annotations

import json
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import yaml


class SkillError(Exception):
    pass


def _semver(v: str) -> tuple[int, int, int]:
    parts = v.split(".")
    if len(parts) != 3 or not all(p.isdigit() for p in parts):
        raise SkillError(f"invalid semver {v!r}")
    return int(parts[0]), int(parts[1]), int(parts[2])


@dataclass
class Skill:
    id: str
    version: str
    owner_agent: str
    description: str
    tools: list[str]
    model: dict[str, Any]
    budget: dict[str, Any]
    autonomy_level: int
    body: str
    schema: dict[str, Any]
    path: Path
    evals_file: Path | None = None
    meta: dict[str, Any] = field(default_factory=dict)

    @property
    def tier(self) -> str:
        return str(self.model.get("tier", "standard"))

    @property
    def input_schema(self) -> dict[str, Any]:
        return self._sub("input")

    @property
    def output_schema(self) -> dict[str, Any]:
        return self._sub("output")

    def _sub(self, name: str) -> dict[str, Any]:
        # keep $defs so internal $refs still resolve
        sub = dict(self.schema["$defs"][name])
        sub["$defs"] = self.schema.get("$defs", {})
        sub.setdefault("$schema", self.schema.get("$schema", "https://json-schema.org/draft/2020-12/schema"))
        return sub


def parse_skill_md(text: str) -> tuple[dict[str, Any], str]:
    if not text.startswith("---"):
        raise SkillError("SKILL.md must start with YAML frontmatter")
    _, fm, body = text.split("---", 2)
    meta = yaml.safe_load(fm) or {}
    if not isinstance(meta, dict):
        raise SkillError("frontmatter must be a mapping")
    return meta, body.strip()


REQUIRED = ("id", "version", "owner_agent", "tools", "model", "budget", "autonomy_level")


def load_skill(d: Path) -> Skill:
    meta, body = parse_skill_md((d / "SKILL.md").read_text(encoding="utf-8"))
    missing = [k for k in REQUIRED if k not in meta]
    if missing:
        raise SkillError(f"{d.name}: frontmatter missing {missing}")
    if meta["id"] != d.name:
        raise SkillError(f"{d.name}: id {meta['id']!r} must match directory name")
    _semver(str(meta["version"]))
    schema = json.loads((d / "schema.json").read_text(encoding="utf-8"))
    if "input" not in schema.get("$defs", {}) or "output" not in schema.get("$defs", {}):
        raise SkillError(f"{d.name}: schema.json needs $defs.input and $defs.output")
    ev = d / (meta.get("evals", {}) or {}).get("file", "evals.jsonl")
    return Skill(
        id=meta["id"],
        version=str(meta["version"]),
        owner_agent=meta["owner_agent"],
        description=meta.get("description", ""),
        tools=list(meta["tools"]),
        model=dict(meta["model"]),
        budget=dict(meta["budget"]),
        autonomy_level=int(meta["autonomy_level"]),
        body=body,
        schema=schema,
        path=d,
        evals_file=ev if ev.exists() else None,
        meta=meta,
    )


class SkillRegistry:
    def __init__(self, skills: list[Skill]) -> None:
        self._by_id: dict[str, list[Skill]] = {}
        for s in skills:
            self._by_id.setdefault(s.id, []).append(s)
        for v in self._by_id.values():
            v.sort(key=lambda s: _semver(s.version), reverse=True)

    @classmethod
    def load(cls, skills_dir: Path) -> SkillRegistry:
        if not skills_dir.is_dir():
            raise SkillError(f"skills dir not found: {skills_dir}")
        return cls([load_skill(p) for p in sorted(skills_dir.iterdir()) if (p / "SKILL.md").exists()])

    def ids(self) -> list[str]:
        return sorted(self._by_id)

    def resolve(self, ref: str) -> Skill:
        """`id`, `id@1.2.3` (exact) or `id@^1` (highest 1.x.y)."""
        sid, _, constraint = ref.partition("@")
        cands = self._by_id.get(sid)
        if not cands:
            raise SkillError(f"unknown skill {sid}")
        if not constraint:
            return cands[0]
        if constraint.startswith("^"):
            major = int(constraint[1:].split(".")[0])
            for s in cands:
                if _semver(s.version)[0] == major:
                    return s
            raise SkillError(f"no {sid} version matches {constraint}")
        for s in cands:
            if s.version == constraint:
                return s
        raise SkillError(f"no {sid} version {constraint}")
