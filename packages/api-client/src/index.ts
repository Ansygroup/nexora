// Typed client for the NEXORA public API (/v1). Types are generated from docs/blueprint/openapi.yaml
// (`pnpm --filter @nexora/api-client gen`); CI fails if the generated file drifts (NX-017).
import createClient from "openapi-fetch";
import type { components, paths } from "./generated/schema";

export type { components, paths };
export type Me = components["schemas"]["Me"];
export type SessionResponse = components["schemas"]["SessionResponse"];
export type Problem = components["schemas"]["Problem"];
export type Approval = components["schemas"]["Approval"];

function readCookie(name: string): string | undefined {
  if (typeof document === "undefined") return undefined;
  return document.cookie
    .split(";")
    .map((c) => c.trim().split("="))
    .find(([k]) => k === name)?.[1];
}

/** Browser/server client. Cookie sessions send the CSRF double-submit header automatically. */
export function createApiClient(baseUrl: string, opts: { token?: string } = {}) {
  const client = createClient<paths>({ baseUrl, credentials: "include" });
  client.use({
    onRequest({ request }) {
      if (opts.token) request.headers.set("authorization", `Bearer ${opts.token}`);
      const csrf = readCookie("nx_csrf");
      if (csrf && !["GET", "HEAD", "OPTIONS"].includes(request.method)) request.headers.set("x-csrf-token", csrf);
      return request;
    },
  });
  return client;
}
