"use client";
import { createApiClient } from "@nexora/api-client";

// Same-origin by default (/v1 is proxied by next.config.ts rewrites).
export const api = createApiClient(process.env.NEXT_PUBLIC_API_BASE_URL ?? "/v1");
