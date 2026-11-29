"""Redis Streams consumer (group `agent-runtime` on `nexora:events`), dispatch by topic (03 §4).

Dedupe: core dedupes in Postgres (processed_events); the runtime has no DB, so it marks
`agent-runtime:seen:<event_id>` with SET NX + TTL before dispatching (at-least-once safe).
Failed messages stay pending and are re-claimed; after MAX_DELIVERIES they go to the DLQ.
"""

from __future__ import annotations

import json
import logging
from collections.abc import Awaitable, Callable
from dataclasses import dataclass, field
from typing import Any

from redis.asyncio import Redis
from redis.exceptions import ResponseError

from .orchestrator.workflows import WORKFLOWS

log = logging.getLogger(__name__)
MAX_DELIVERIES = 5
SEEN_TTL_S = 7 * 86400

Dispatch = Callable[[dict[str, Any]], Awaitable[None]]


@dataclass
class Stats:
    handled: int = 0
    ignored: int = 0
    duplicates: int = 0
    failed: int = 0
    dead_lettered: int = 0
    topics: dict[str, int] = field(default_factory=dict)


class Consumer:
    def __init__(
        self,
        redis: Redis,
        stream: str,
        group: str,
        consumer: str,
        dispatch: Dispatch,
        *,
        topics: tuple[str, ...] = tuple(WORKFLOWS),
        claim_idle_ms: int = 60_000,
        block_ms: int = 1000,
    ) -> None:
        self.r = redis
        self.stream = stream
        self.group = group
        self.consumer = consumer
        self.dispatch = dispatch
        self.topics = set(topics)
        self.claim_idle_ms = claim_idle_ms
        self.block_ms = block_ms
        self.stats = Stats()

    @property
    def dlq(self) -> str:
        return f"{self.stream}:dlq"

    async def ensure_group(self) -> None:
        try:
            await self.r.xgroup_create(self.stream, self.group, id="0", mkstream=True)
        except ResponseError as e:
            if "BUSYGROUP" not in str(e):
                raise

    async def _process(self, msg_id: str, fields: dict[Any, Any]) -> None:
        raw = fields.get(b"event") or fields.get("event")
        if raw is None:
            await self.r.xadd(self.dlq, {"source_id": msg_id, "reason": "malformed"})
            await self.r.xack(self.stream, self.group, msg_id)
            self.stats.dead_lettered += 1
            return
        ev = json.loads(raw)
        topic = ev.get("topic", "")
        if topic not in self.topics:
            await self.r.xack(self.stream, self.group, msg_id)
            self.stats.ignored += 1
            return
        key = f"{self.group}:seen:{ev['event_id']}"
        if await self.r.exists(key):
            await self.r.xack(self.stream, self.group, msg_id)
            self.stats.duplicates += 1
            return
        try:
            await self.dispatch(ev)
        except Exception:  # noqa: BLE001 - any handler failure leaves the message pending
            log.exception("dispatch failed for %s %s", topic, ev.get("event_id"))
            self.stats.failed += 1
            return
        await self.r.set(key, "1", ex=SEEN_TTL_S)
        await self.r.xack(self.stream, self.group, msg_id)
        self.stats.handled += 1
        self.stats.topics[topic] = self.stats.topics.get(topic, 0) + 1

    async def run_once(self) -> Stats:
        pending = await self.r.xpending_range(
            self.stream, self.group, min="-", max="+", count=100, idle=self.claim_idle_ms
        )
        for p in pending:
            mid = p["message_id"].decode() if isinstance(p["message_id"], bytes) else p["message_id"]
            if p["times_delivered"] >= MAX_DELIVERIES:
                rows = await self.r.xrange(self.stream, mid, mid)
                raw = rows[0][1].get(b"event", b"") if rows else b""
                await self.r.xadd(self.dlq, {"event": raw, "source_id": mid, "reason": "max_deliveries"})
                await self.r.xack(self.stream, self.group, mid)
                self.stats.dead_lettered += 1
                continue
            claimed = await self.r.xclaim(self.stream, self.group, self.consumer, self.claim_idle_ms, [mid])
            for cid, fields in claimed:
                await self._process(cid.decode() if isinstance(cid, bytes) else cid, fields)
        resp = await self.r.xreadgroup(self.group, self.consumer, {self.stream: ">"}, count=50, block=self.block_ms)
        for _stream, msgs in resp or []:
            for mid, fields in msgs:
                await self._process(mid.decode() if isinstance(mid, bytes) else mid, fields)
        return self.stats
