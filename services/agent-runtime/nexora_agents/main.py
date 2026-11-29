"""Entry point: FastAPI (/healthz, /metrics only) + background consumer loop."""

from __future__ import annotations

import asyncio
import contextlib
import logging
import uuid
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from typing import Any

from fastapi import FastAPI
from fastapi.responses import PlainTextResponse

from .agents.base import load_agents
from .config import Settings
from .consumer import Consumer
from .orchestrator.workflows import plan_for
from .skills.registry import SkillRegistry

log = logging.getLogger("nexora_agents")


def create_app(settings: Settings | None = None) -> FastAPI:
    s = settings or Settings.from_env()
    registry = SkillRegistry.load(s.skills_dir)
    agents = load_agents(s.agents_dir)
    state: dict[str, Any] = {"consumer": None, "planned": 0}

    async def dispatch(ev: dict[str, Any]) -> None:
        steps = plan_for(ev["topic"], ev.get("payload") or {})
        # Phase 0: plan only. Phase 1 creates the runs in core and executes the skills.
        state["planned"] += 1
        log.info("planned %s -> %s", ev["topic"], [(st.agent, st.skill, st.group) for st in steps or []])

    @asynccontextmanager
    async def lifespan(_: FastAPI) -> AsyncIterator[None]:
        task = None
        if s.redis_url and s.agents_enabled:
            from redis.asyncio import Redis

            r = Redis.from_url(s.redis_url)
            c = Consumer(r, s.events_stream, s.consumer_group, f"agent-runtime-{uuid.uuid4().hex[:8]}", dispatch)
            await c.ensure_group()
            state["consumer"] = c

            async def loop() -> None:
                while True:
                    try:
                        await c.run_once()
                    except Exception:  # noqa: BLE001
                        log.exception("consumer round failed")
                        await asyncio.sleep(1)

            task = asyncio.create_task(loop())
        else:
            log.warning("consumer disabled (REDIS_URL unset or AGENTS_ENABLED=false)")
        yield
        if task:
            task.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await task

    app = FastAPI(title="nexora-agent-runtime", lifespan=lifespan, docs_url=None, redoc_url=None, openapi_url=None)

    @app.get("/healthz")
    async def healthz() -> dict[str, Any]:
        return {"status": "ok", "skills": registry.ids(), "agents": len(agents)}

    @app.get("/metrics", response_class=PlainTextResponse)
    async def metrics() -> str:
        c: Consumer | None = state["consumer"]
        st = c.stats if c else None
        lines = [
            "# TYPE agent_runtime_events_handled_total counter",
            f"agent_runtime_events_handled_total {st.handled if st else 0}",
            "# TYPE agent_runtime_events_failed_total counter",
            f"agent_runtime_events_failed_total {st.failed if st else 0}",
            "# TYPE agent_runtime_events_dead_lettered_total counter",
            f"agent_runtime_events_dead_lettered_total {st.dead_lettered if st else 0}",
            "# TYPE agent_runtime_skills_loaded gauge",
            f"agent_runtime_skills_loaded {len(registry.ids())}",
        ]
        return "\n".join(lines) + "\n"

    return app


def run() -> None:  # pragma: no cover - process entry
    import uvicorn

    logging.basicConfig(level=logging.INFO)
    uvicorn.run(create_app(), host="0.0.0.0", port=8090)  # noqa: S104 - container port


if __name__ == "__main__":  # pragma: no cover
    run()
