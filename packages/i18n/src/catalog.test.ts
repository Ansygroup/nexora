import { test } from "node:test";
import assert from "node:assert/strict";
import { messages } from "./index.ts";

function keys(o: Record<string, unknown>, p = ""): string[] {
  return Object.entries(o).flatMap(([k, v]) => (v && typeof v === "object" ? keys(v as Record<string, unknown>, p + k + ".") : [p + k]));
}

test("ar and en catalogs have identical keys", () => {
  assert.deepEqual(keys(messages.ar).sort(), keys(messages.en).sort());
});
