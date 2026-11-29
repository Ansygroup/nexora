// Same-origin proxy /v1/* -> core-api, resolved at RUNTIME from API_ORIGIN (hosting is an open
// decision, so the origin must not be baked in at build time). Keeps session cookies first-party.
import type { NextRequest } from "next/server";

export const dynamic = "force-dynamic";

const HOP = new Set(["connection", "keep-alive", "transfer-encoding", "upgrade", "host", "content-length"]);

async function proxy(req: NextRequest, ctx: { params: Promise<{ path: string[] }> }): Promise<Response> {
  const origin = process.env.API_ORIGIN ?? "http://localhost:8080";
  const { path } = await ctx.params;
  const url = `${origin.replace(/\/$/, "")}/v1/${path.map(encodeURIComponent).join("/")}${req.nextUrl.search}`;
  const headers = new Headers();
  req.headers.forEach((v, k) => {
    if (!HOP.has(k)) headers.set(k, v);
  });
  const hasBody = !["GET", "HEAD"].includes(req.method);
  let upstream: Response;
  try {
    upstream = await fetch(url, {
      method: req.method,
      headers,
      body: hasBody ? await req.arrayBuffer() : undefined,
      redirect: "manual",
      cache: "no-store",
    });
  } catch {
    return Response.json(
      { type: "about:blank", title: "API unavailable", status: 502, code: "upstream_unavailable" },
      { status: 502, headers: { "content-type": "application/problem+json" } },
    );
  }
  const out = new Headers();
  upstream.headers.forEach((v, k) => {
    if (!HOP.has(k) && k !== "set-cookie" && k !== "content-encoding") out.set(k, v);
  });
  for (const c of upstream.headers.getSetCookie()) out.append("set-cookie", c);
  return new Response(upstream.body, { status: upstream.status, headers: out });
}

export { proxy as GET, proxy as POST, proxy as PUT, proxy as PATCH, proxy as DELETE };
