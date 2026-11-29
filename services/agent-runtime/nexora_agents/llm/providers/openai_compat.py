"""OpenAI-compatible chat-completions adapter (works with any vendor/gateway exposing that API).

Configured only through env (see llm/registry.py); nothing vendor-specific is hardcoded:
  LLM_BASE_URL_<PROVIDER>  e.g. the vendor's /v1 base URL
  LLM_API_KEY_<PROVIDER>   secret from the secret manager (never in git)
"""

from __future__ import annotations

from typing import Any

import httpx

from ..base import Completion, Message, ProviderError, Usage


class OpenAICompatProvider:
    def __init__(
        self,
        *,
        name: str,
        model: str,
        base_url: str,
        api_key: str | None,
        timeout_s: float = 60.0,
        transport: httpx.AsyncBaseTransport | None = None,
    ) -> None:
        if not base_url:
            raise ValueError(f"LLM_BASE_URL_{name.upper()} is required for provider {name}")
        self.name = name
        self.model = model
        self._base = base_url.rstrip("/")
        self._key = api_key
        self._timeout = timeout_s
        self._transport = transport

    async def complete(
        self,
        messages: list[Message],
        *,
        json_schema: dict[str, Any] | None = None,
        max_tokens: int = 1024,
        temperature: float = 0.2,
    ) -> Completion:
        body: dict[str, Any] = {
            "model": self.model,
            "messages": [{"role": m.role, "content": m.content} for m in messages],
            "max_tokens": max_tokens,
            "temperature": temperature,
        }
        if json_schema is not None:
            # Broadest-compatible JSON mode; the runner validates against the schema anyway.
            body["response_format"] = {"type": "json_object"}
        headers = {"content-type": "application/json"}
        if self._key:
            headers["authorization"] = f"Bearer {self._key}"
        try:
            async with httpx.AsyncClient(timeout=self._timeout, transport=self._transport) as c:
                r = await c.post(f"{self._base}/chat/completions", json=body, headers=headers)
        except httpx.TimeoutException as e:
            raise ProviderError("timeout", retryable=True) from e
        except httpx.HTTPError as e:
            raise ProviderError(f"transport error: {type(e).__name__}", retryable=True) from e
        if r.status_code >= 500 or r.status_code == 429:
            raise ProviderError(f"upstream {r.status_code}", retryable=True)
        if r.status_code >= 400:
            raise ProviderError(f"upstream {r.status_code}", retryable=False)
        data = r.json()
        try:
            text = data["choices"][0]["message"]["content"] or ""
        except (KeyError, IndexError, TypeError) as e:
            raise ProviderError("malformed response") from e
        u = data.get("usage") or {}
        return Completion(
            text=text,
            usage=Usage(tokens_in=int(u.get("prompt_tokens", 0)), tokens_out=int(u.get("completion_tokens", 0))),
            provider=self.name,
            model=data.get("model", self.model),
            raw=None,
        )
