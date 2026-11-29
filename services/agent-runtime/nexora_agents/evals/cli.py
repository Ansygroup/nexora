"""`nexora-agents evals --skill <id>`: run a skill's evals.jsonl through the runner.

Assertions supported: schema, jsonpath_exists ($.a[0].b), contains_any ($.a[*].b), not_contains.
Fixture files referenced by evals (page audits) are produced in Phase 1; cases whose fixtures are
missing are reported as `skipped`, not passed.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import sys
import uuid
from typing import Any

from ..config import Settings
from ..llm.registry import Pricing, TierRouter
from ..skills.registry import Skill, SkillRegistry
from ..skills.runner import SkillRunner


def _path(doc: Any, path: str) -> list[Any]:
    """Tiny JSONPath subset: $.a.b[0].c and [*]."""
    cur = [doc]
    for tok in path.lstrip("$").replace("[", ".[").split("."):
        if not tok:
            continue
        nxt: list[Any] = []
        for c in cur:
            if tok == "[*]":
                nxt.extend(c if isinstance(c, list) else [])
            elif tok.startswith("["):
                i = int(tok[1:-1])
                if isinstance(c, list) and len(c) > i:
                    nxt.append(c[i])
            elif isinstance(c, dict) and tok in c:
                nxt.append(c[tok])
        cur = nxt
    return cur


def check(assertion: dict[str, Any], output: Any) -> bool:
    t = assertion.get("type")
    if t == "schema":
        return True  # the runner only returns `succeeded` after schema validation
    if t == "jsonpath_exists":
        return bool(_path(output, assertion["path"]))
    if t == "contains_any":
        return any(v in assertion["values"] for v in _path(output, assertion["path"]))
    if t == "not_contains":
        return assertion["value"] not in json.dumps(output, ensure_ascii=False)
    raise ValueError(f"unknown assertion {t}")


def load_cases(skill: Skill) -> list[dict[str, Any]]:
    if not skill.evals_file:
        return []
    return [json.loads(line) for line in skill.evals_file.read_text(encoding="utf-8").splitlines() if line.strip()]


async def run_evals(skill: Skill, runner: SkillRunner) -> dict[str, Any]:
    results = []
    for case in load_cases(skill):
        missing = [f for f in (case.get("fixtures") or {}).values() if not (skill.path / f).exists()]
        if missing:
            results.append({"id": case["id"], "status": "skipped", "reason": f"missing fixtures {missing}"})
            continue
        task = {
            "task_id": str(uuid.uuid4()),
            "tenant_id": str(uuid.uuid4()),
            "correlation_id": str(uuid.uuid4()),
            "agent": skill.owner_agent,
            "skill": skill.id,
            "skill_version": skill.version,
            "goal": case.get("description", ""),
            "input": case["input"],
            "budget": {"max_cost_usd_micros": 1_000_000, "max_tool_calls": 20, "deadline_at": "2100-01-01T00:00:00Z"},
            "autonomy_level": 1,
            "created_at": "2026-01-01T00:00:00Z",
        }
        out = await runner.run(skill, task)
        ok = out.result["status"] == "succeeded" and all(check(a, out.result["output"]) for a in case.get("assert", []))
        results.append({"id": case["id"], "status": "pass" if ok else "fail"})
    ran = [r for r in results if r["status"] != "skipped"]
    rate = (sum(r["status"] == "pass" for r in ran) / len(ran)) if ran else None
    return {"skill": skill.id, "version": skill.version, "cases": results, "pass_rate": rate}


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="nexora-agents")
    sub = p.add_subparsers(dest="cmd", required=True)
    e = sub.add_parser("evals")
    e.add_argument("--skill", required=True)
    sub.add_parser("skills")
    args = p.parse_args(argv)
    s = Settings.from_env()
    reg = SkillRegistry.load(s.skills_dir)
    if args.cmd == "skills":
        for sid in reg.ids():
            sk = reg.resolve(sid)
            print(f"{sk.id}@{sk.version} tier={sk.tier} tools={','.join(sk.tools)}")
        return 0
    skill = reg.resolve(args.skill)
    runner = SkillRunner(TierRouter.from_env(), Pricing.load(), s.schemas_dir)
    report = asyncio.run(run_evals(skill, runner))
    print(json.dumps(report, ensure_ascii=False, indent=2))
    threshold = float((skill.meta.get("evals") or {}).get("pass_threshold", 0.9))
    return 0 if report["pass_rate"] is None or report["pass_rate"] >= threshold else 1


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
