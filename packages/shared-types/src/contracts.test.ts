import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { AGENTS, TOOLS } from "./index.ts";

const root = new URL("../../../", import.meta.url);
const read = (p: string) => JSON.parse(readFileSync(new URL(p, root), "utf8"));

test("TOOLS mirrors schemas/tool-call.schema.json", () => {
  assert.deepEqual([...TOOLS], read("schemas/tool-call.schema.json").properties.tool.enum);
});

test("AGENTS mirrors schemas/agent-task.schema.json", () => {
  assert.deepEqual([...AGENTS], read("schemas/agent-task.schema.json").properties.agent.enum);
});

test("Rust nexora-types has the same TOOLS", () => {
  const rs = readFileSync(new URL("crates/nexora-types/src/lib.rs", root), "utf8");
  const block = rs.slice(rs.indexOf("pub const TOOLS"), rs.indexOf("];", rs.indexOf("pub const TOOLS")));
  const names = [...block.matchAll(/"([a-z_.]+)"/g)].map((m) => m[1]);
  assert.deepEqual(names, [...TOOLS]);
});
