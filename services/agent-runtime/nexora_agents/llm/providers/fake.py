"""Deterministic fake provider: no network, no key. Default for dev/tests while the AI vendor is undecided.

Given a JSON schema it returns the smallest document that validates (or a canned response
registered for a prompt substring), so the whole pipeline can be exercised end to end.
"""

from __future__ import annotations

import json
from typing import Any

from ..base import Completion, Message, Usage


def _example(schema: dict[str, Any], root: dict[str, Any]) -> Any:
    if "$ref" in schema:
        ref = schema["$ref"]
        node: Any = root
        for part in ref.lstrip("#/").split("/"):
            node = node[part]
        return _example(node, root)
    if "const" in schema:
        return schema["const"]
    if "enum" in schema:
        non_null = [v for v in schema["enum"] if v is not None]
        return non_null[0] if non_null else None
    t = schema.get("type")
    if isinstance(t, list):
        t = next((x for x in t if x != "null"), "null")
    if t == "object":
        props = schema.get("properties", {})
        out = {k: _example(props[k], root) for k in schema.get("required", []) if k in props}
        for k in props:  # honour minProperties (e.g. {"ar": ..} | {"en": ..} localized strings)
            if len(out) >= schema.get("minProperties", 0):
                break
            out.setdefault(k, _example(props[k], root))
        return out
    if t == "array":
        n = schema.get("minItems", 0)
        return [_example(schema.get("items", {}), root) for _ in range(n)]
    if t == "string":
        if "pattern" in schema and schema["pattern"].startswith("^page_audit:"):
            return "page_audit:00000000-0000-7000-8000-0000000000a1#has_analytics"
        if schema.get("pattern") == "^#[0-9A-Fa-f]{6}$":
            return "#1f2937"
        if schema.get("format") == "uuid":
            return "00000000-0000-7000-8000-000000000000"
        if schema.get("format") == "uri":
            return "https://example.test/"
        if schema.get("format") == "date-time":
            return "2026-01-01T00:00:00Z"
        n = max(schema.get("minLength", 0), 1)
        return ("x" * n)[: schema.get("maxLength", n)]
    if t == "integer":
        return int(schema.get("minimum", 0))
    if t == "number":
        return float(schema.get("minimum", 0))
    if t == "boolean":
        return False
    return None


def example_for(schema: dict[str, Any]) -> Any:
    """Minimal instance of `schema` (used by FakeProvider and tests)."""
    return _example(schema, schema)


class FakeProvider:
    name = "fake"

    def __init__(self, model: str = "fake-1") -> None:
        self.model = model
        self.canned: list[tuple[str, str]] = []
        self.calls: list[list[Message]] = []

    def register(self, prompt_contains: str, response: str | dict[str, Any]) -> None:
        self.canned.append((prompt_contains, response if isinstance(response, str) else json.dumps(response)))

    async def complete(
        self,
        messages: list[Message],
        *,
        json_schema: dict[str, Any] | None = None,
        max_tokens: int = 1024,
        temperature: float = 0.2,
    ) -> Completion:
        self.calls.append(messages)
        prompt = "\n".join(m.content for m in messages)
        text = next((r for k, r in self.canned if k in prompt), None)
        if text is None:
            text = json.dumps(example_for(json_schema), ensure_ascii=False) if json_schema else "ok"
        usage = Usage(tokens_in=max(1, len(prompt) // 4), tokens_out=max(1, len(text) // 4))
        return Completion(text=text, usage=usage, provider=self.name, model=self.model)
