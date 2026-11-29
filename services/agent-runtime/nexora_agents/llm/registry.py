"""tier -> provider/model from env (05 §5).

  LLM_PROVIDER_SMALL / LLM_PROVIDER_STANDARD / LLM_PROVIDER_LARGE = "<kind>:<model>[@<name>]"
     kind  = fake | openai_compat
     name  = provider label used for LLM_API_KEY_<NAME> / LLM_BASE_URL_<NAME> (defaults to kind)
  LLM_FALLBACK_<TIER> = same format (optional; used after 2 retryable failures)

Default when nothing is set: fake:fake-1 for every tier (no vendor chosen yet).
"""

from __future__ import annotations

import logging
import os
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import yaml

from .base import Completion, LLMProvider, Message, ProviderError
from .providers.fake import FakeProvider
from .providers.openai_compat import OpenAICompatProvider

log = logging.getLogger(__name__)
TIERS = ("small", "standard", "large")


@dataclass(frozen=True)
class ProviderSpec:
    kind: str
    model: str
    name: str

    @classmethod
    def parse(cls, raw: str) -> ProviderSpec:
        kind, _, rest = raw.partition(":")
        model, _, name = rest.partition("@")
        kind = kind.strip()
        if kind not in ("fake", "openai_compat") or not model.strip():
            raise ValueError(
                f"invalid LLM provider spec {raw!r} (expected fake:<model> or openai_compat:<model>[@name])"
            )
        return cls(kind=kind, model=model.strip(), name=(name.strip() or kind))


def build_provider(spec: ProviderSpec, env: dict[str, str]) -> LLMProvider:
    if spec.kind == "fake":
        return FakeProvider(model=spec.model)
    key = spec.name.upper()
    return OpenAICompatProvider(
        name=spec.name,
        model=spec.model,
        base_url=env.get(f"LLM_BASE_URL_{key}", ""),
        api_key=env.get(f"LLM_API_KEY_{key}") or None,
    )


class Pricing:
    def __init__(self, table: dict[str, dict[str, float]]) -> None:
        self.table = table

    @classmethod
    def load(cls, path: Path | None = None) -> Pricing:
        p = path or Path(__file__).with_name("pricing.yaml")
        data = yaml.safe_load(p.read_text(encoding="utf-8")) or {}
        return cls(data.get("models") or {})

    def cost_micros(self, model: str, tokens_in: int, tokens_out: int) -> int:
        row = self.table.get(model)
        if row is None:
            log.warning("no pricing for model %s; counting cost as 0", model)
            return 0
        usd = tokens_in * float(row.get("input_per_m", 0)) / 1e6 + tokens_out * float(row.get("output_per_m", 0)) / 1e6
        return round(usd * 1_000_000)


class TierRouter:
    """Routes a tier to its provider, with one fallback after two retryable failures."""

    def __init__(self, primary: dict[str, LLMProvider], fallback: dict[str, LLMProvider] | None = None) -> None:
        self.primary = primary
        self.fallback = fallback or {}

    @classmethod
    def from_env(cls, env: dict[str, str] | None = None) -> TierRouter:
        e = dict(os.environ if env is None else env)
        primary: dict[str, LLMProvider] = {}
        fallback: dict[str, LLMProvider] = {}
        for tier in TIERS:
            raw = e.get(f"LLM_PROVIDER_{tier.upper()}") or "fake:fake-1"
            primary[tier] = build_provider(ProviderSpec.parse(raw), e)
            fb = e.get(f"LLM_FALLBACK_{tier.upper()}")
            if fb:
                fallback[tier] = build_provider(ProviderSpec.parse(fb), e)
        return cls(primary, fallback)

    def provider(self, tier: str) -> LLMProvider:
        if tier not in self.primary:
            raise KeyError(f"unknown tier {tier}")
        return self.primary[tier]

    async def complete(self, tier: str, messages: list[Message], **kw: Any) -> Completion:
        p = self.provider(tier)
        last: ProviderError | None = None
        for _ in range(2):
            try:
                return await p.complete(messages, **kw)
            except ProviderError as e:
                last = e
                if not e.retryable:
                    raise
        fb = self.fallback.get(tier)
        if fb is None:
            assert last is not None
            raise last
        log.warning("tier %s: primary %s failed twice, using fallback %s", tier, p.name, fb.name)
        return await fb.complete(messages, **kw)
