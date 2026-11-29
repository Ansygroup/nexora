from __future__ import annotations

import json

import httpx
import pytest

from nexora_agents.llm.base import Completion, Message, ProviderError, Usage
from nexora_agents.llm.providers.fake import FakeProvider
from nexora_agents.llm.providers.openai_compat import OpenAICompatProvider
from nexora_agents.llm.registry import Pricing, ProviderSpec, TierRouter


async def test_openai_compat_request_and_usage() -> None:
    seen = {}

    def handler(req: httpx.Request) -> httpx.Response:
        seen["url"] = str(req.url)
        seen["auth"] = req.headers.get("authorization")
        seen["body"] = json.loads(req.content)
        return httpx.Response(
            200,
            json={
                "model": "m-1",
                "choices": [{"message": {"role": "assistant", "content": '{"ok": true}'}}],
                "usage": {"prompt_tokens": 12, "completion_tokens": 3},
            },
        )

    p = OpenAICompatProvider(
        name="acme",
        model="m-1",
        base_url="https://llm.invalid/v1/",
        api_key="k-test",
        transport=httpx.MockTransport(handler),
    )
    c = await p.complete([Message("user", "hi")], json_schema={"type": "object"}, max_tokens=50)
    assert seen["url"] == "https://llm.invalid/v1/chat/completions"
    assert seen["auth"] == "Bearer k-test"
    assert seen["body"]["response_format"] == {"type": "json_object"}
    assert seen["body"]["max_tokens"] == 50
    assert c.text == '{"ok": true}' and c.usage.tokens_in == 12 and c.usage.tokens_out == 3


@pytest.mark.parametrize("status,retryable", [(500, True), (429, True), (400, False)])
async def test_openai_compat_errors(status: int, retryable: bool) -> None:
    p = OpenAICompatProvider(
        name="x",
        model="m",
        base_url="https://llm.invalid/v1",
        api_key=None,
        transport=httpx.MockTransport(lambda r: httpx.Response(status, json={})),
    )
    with pytest.raises(ProviderError) as e:
        await p.complete([Message("user", "hi")])
    assert e.value.retryable is retryable


def test_openai_compat_requires_base_url() -> None:
    with pytest.raises(ValueError):
        OpenAICompatProvider(name="x", model="m", base_url="", api_key=None)


def test_registry_defaults_to_fake_and_parses_env() -> None:
    r = TierRouter.from_env({})
    assert all(r.provider(t).name == "fake" for t in ("small", "standard", "large"))
    r = TierRouter.from_env(
        {
            "LLM_PROVIDER_STANDARD": "openai_compat:model-x@acme",
            "LLM_BASE_URL_ACME": "https://llm.invalid/v1",
            "LLM_API_KEY_ACME": "k",
        }
    )
    p = r.provider("standard")
    assert p.name == "acme" and p.model == "model-x"
    with pytest.raises(ValueError):
        ProviderSpec.parse("somevendor:x")
    with pytest.raises(ValueError):
        ProviderSpec.parse("fake:")


class Flaky:
    name = "flaky"
    model = "f"

    def __init__(self) -> None:
        self.calls = 0

    async def complete(self, messages, **kw) -> Completion:
        self.calls += 1
        raise ProviderError("upstream 503", retryable=True)


async def test_fallback_after_two_retryable_failures() -> None:
    flaky, fb = Flaky(), FakeProvider("fake-fb")
    r = TierRouter({"standard": flaky}, {"standard": fb})
    c = await r.complete("standard", [Message("user", "x")])
    assert flaky.calls == 2 and c.model == "fake-fb"
    with pytest.raises(ProviderError):
        await TierRouter({"standard": Flaky()}).complete("standard", [Message("user", "x")])


def test_pricing() -> None:
    p = Pricing({"m": {"input_per_m": 1.0, "output_per_m": 4.0}})
    assert p.cost_micros("m", 1_000_000, 500_000) == 3_000_000
    assert p.cost_micros("unknown", 10, 10) == 0
    assert Pricing.load().cost_micros("fake-1", 100, 100) == 0


async def test_fake_canned_and_usage() -> None:
    f = FakeProvider()
    f.register("special", {"a": 1})
    c = await f.complete([Message("user", "a special prompt")])
    assert json.loads(c.text) == {"a": 1}
    assert isinstance(c.usage, Usage) and c.usage.tokens_in > 0
