"""Typed client for core's internal API (03 §4). The runtime never touches the DB."""

from __future__ import annotations

from typing import Any

import httpx


class CoreError(Exception):
    def __init__(self, status: int, body: Any) -> None:
        super().__init__(f"core returned {status}")
        self.status = status
        self.body = body


class ToolsClient:
    def __init__(
        self,
        base_url: str,
        token: str,
        *,
        transport: httpx.AsyncBaseTransport | None = None,
        timeout_s: float = 30.0,
    ) -> None:
        if not token:
            raise ValueError("INTERNAL_API_TOKEN is required")
        self._base = base_url.rstrip("/")
        self._token = token
        self._transport = transport
        self._timeout = timeout_s

    def _headers(self, run_id: str) -> dict[str, str]:
        return {"authorization": f"Bearer {self._token}", "x-agent-run-id": run_id}

    async def _post(self, path: str, run_id: str, body: dict[str, Any]) -> Any:
        async with httpx.AsyncClient(timeout=self._timeout, transport=self._transport) as c:
            r = await c.post(f"{self._base}{path}", json=body, headers=self._headers(run_id))
        if r.status_code >= 400:
            try:
                payload: Any = r.json()
            except ValueError:
                payload = r.text
            raise CoreError(r.status_code, payload)
        return r.json() if r.content else None

    async def start(self, run_id: str, provider: str, model: str) -> dict[str, Any]:
        return await self._post(f"/agent-runs/{run_id}/start", run_id, {"model_provider": provider, "model": model})

    async def tool_call(
        self, run_id: str, tool: str, args: dict[str, Any], idempotency_key: str | None = None
    ) -> dict[str, Any]:
        body: dict[str, Any] = {"agent_run_id": run_id, "tool": tool, "args": args}
        if idempotency_key:
            body["idempotency_key"] = idempotency_key
        return await self._post("/tool-calls", run_id, body)

    async def record_llm(
        self, run_id: str, *, provider: str, model: str, tokens_in: int, tokens_out: int, cost_usd_micros: int
    ) -> dict[str, Any]:
        return await self.tool_call(
            run_id,
            "llm.complete",
            {
                "model_provider": provider,
                "model": model,
                "tokens_in": tokens_in,
                "tokens_out": tokens_out,
                "cost_usd_micros": cost_usd_micros,
            },
        )

    async def create_child(self, parent_run_id: str, task: dict[str, Any]) -> str:
        res = await self._post("/agent-runs", parent_run_id, task)
        return str(res["task_id"])

    async def heartbeat(self, run_id: str, step: str, pct: float) -> None:
        await self._post(f"/agent-runs/{run_id}/heartbeat", run_id, {"step": step, "pct": pct})

    async def result(self, run_id: str, result: dict[str, Any]) -> None:
        await self._post(f"/agent-runs/{run_id}/result", run_id, result)
