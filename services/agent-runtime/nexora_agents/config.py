"""Runtime configuration from env (names follow 01-repo-structure §4). No hardcoded vendor."""

from __future__ import annotations

import os
from dataclasses import dataclass, field
from pathlib import Path


def _repo_root() -> Path:
    # services/agent-runtime/nexora_agents/config.py -> repo root
    return Path(__file__).resolve().parents[3]


@dataclass(frozen=True)
class Settings:
    redis_url: str | None = None
    events_stream: str = "nexora:events"
    consumer_group: str = "agent-runtime"
    core_internal_url: str = "http://localhost:8080/internal/v1"
    internal_api_token: str | None = None
    skills_dir: Path = field(default_factory=lambda: _repo_root() / "skills")
    agents_dir: Path = field(default_factory=lambda: _repo_root() / "agents")
    schemas_dir: Path = field(default_factory=lambda: _repo_root() / "schemas")
    agents_enabled: bool = True
    skills_disabled: tuple[str, ...] = ()

    @classmethod
    def from_env(cls, env: dict[str, str] | None = None) -> Settings:
        e = os.environ if env is None else env
        root = _repo_root()

        def get(name: str) -> str | None:
            v = e.get(name)
            return v if v and v.strip() else None

        return cls(
            redis_url=get("REDIS_URL"),
            events_stream=get("EVENTS_STREAM") or "nexora:events",
            consumer_group=get("AGENT_CONSUMER_GROUP") or "agent-runtime",
            core_internal_url=get("CORE_INTERNAL_URL") or "http://localhost:8080/internal/v1",
            internal_api_token=get("INTERNAL_API_TOKEN"),
            skills_dir=Path(get("SKILLS_DIR") or root / "skills"),
            agents_dir=Path(get("AGENTS_DIR") or root / "agents"),
            schemas_dir=Path(get("SCHEMAS_DIR") or root / "schemas"),
            agents_enabled=(get("AGENTS_ENABLED") or "true").lower() != "false",
            skills_disabled=tuple(s.strip() for s in (get("SKILLS_DISABLED") or "").split(",") if s.strip()),
        )
