# NEXORA v2 — Phase 0 (Foundation) status

Source of truth: `docs/blueprint/09-roadmap.md` (Phase 0 = NX-001 … NX-018). Last updated 2026-11-29.

**Legend:** **done** = implemented, and the roadmap's acceptance check is automated and passing locally. **partial** = implemented, but part of the acceptance check could not be run here or is deliberately deferred (the reason is given). **not started** = no code yet.

## How everything was verified (local sandbox, 2026-11-29)

The sandbox has no Docker. Postgres 16.2 and Redis 7.2.6 run natively, started by `scripts/local-services.sh start`.

| Check | Command | Result |
|---|---|---|
| Rust format | `cargo fmt --all --check` | clean |
| Rust lint | `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| Rust tests (real Postgres + Redis) | `make test-rust` | **29 passed**: 9 unit, 19 integration, 1 nexora-types |
| Python lint | `uv run ruff check` and `uv run ruff format --check` (agent-runtime) | clean |
| Python tests (real Redis) | `make test-python` | **24 passed** |
| TS typecheck | `pnpm -r typecheck` (web + 4 packages) | clean |
| TS tests | `pnpm -r --if-present test` | **4 passed**: contract enums vs JSON Schemas and Rust; ar/en catalog keys |
| Web build | `pnpm --filter web build` (Next.js 15.5) | success; `/ar` and `/en` × home, login, signup, dashboard |
| OpenAPI | `openapi-spec-validator docs/blueprint/openapi.yaml` | OK |
| OpenAPI route check | `scripts/check-openapi-routes.py` against `nexora-core routes` | 16 implemented routes all documented; 38 are later phases. An undocumented route makes it exit 1 (tested). |
| End-to-end smoke | `scripts/smoke-e2e.sh` | **SMOKE OK** (details below) |

The end-to-end smoke runs these steps in order:
1. Creates a fresh database and runs `nexora-core migrate` **twice** (the second run is a no-op).
2. Starts core-api, and the web app with `next start` proxying `/v1/*` at runtime.
3. `/` redirects 307 to `/ar`. `/ar/signup` is served as `<html lang="ar" dir="rtl">` and `/en/login` as `lang="en" dir="ltr"`.
4. Signup through the web proxy returns 201 with an Arabic tenant name. `GET /me` with the cookie returns 200, and `/approvals` returns 200.
5. Logout without the CSRF header returns 403; with the header it returns 204. `/me` then returns 401.
6. The 11th login attempt returns 429 with `Retry-After`.
7. A row inserted into the outbox is published by the relay to the Redis stream.

The integration-test harness creates a fresh database per test, applies `infrastructure/compose/initdb/00_roles.sql` and all migrations (twice), and connects as the real `nexora_app` / `nexora_worker` roles. RLS is never bypassed except by the owner pool used for setup and assertions.

## Tickets

| Ticket | Status | What exists | How it was verified |
|---|---|---|---|
| NX-001 monorepo init | **done**, with one deviation | The basics are all in place (see note below). The live code is copied byte-identical into `legacy/worker/`: `source/**`, `wrangler.jsonc`, `schema.sql`, `.dev.vars.example` and README, with `SHA256SUMS`. | `sha256sum -c SHA256SUMS` passes, and `cmp` against the live snapshot repo shows no differences. All the build and test commands above pass. |
| NX-002 compose + initdb | **partial** | `infrastructure/compose/docker-compose.yml` defines postgres 16, redis 7, minio, mailpit, chromium, optional n8n, and an `app` profile (see note below). Also `initdb/00_roles.sql` and `01_passwords.sh`. | `00_roles.sql` is applied by every test and by the smoke run on real Postgres. The compose file itself has **not been run** (no Docker here). |
| NX-003 CI | **partial** | `infrastructure/ci/github-workflows/ci.yml` (staged there because the Muse GitHub App cannot write `.github/workflows/*`, push returned 403; one `git mv` activates it, see that folder's README) has these jobs: rust (fmt, clippy, test with Postgres + Redis services, migrate twice), openapi, python, web, and security (gitleaks, cargo audit, pnpm audit). Also `.gitleaks.toml`. | Every command in it was run locally. The workflow itself has **not yet run on GitHub Actions**. The `parity`, `evals` and `e2e` jobs are Phase 1 (they need site-audit fixtures and Playwright). |
| NX-004 core-api skeleton | **done** | config from env, tracing, `/healthz`, `/readyz` (503 without DB or with pending migrations), `/metrics`, problem+json errors with request_id and instance, request-id propagation, 1 MB body limit, panic → generic 500 | `health_ready_problem_shape_and_request_id`, `readyz_is_503_without_database` |
| NX-005 migration 0001 + TenantTx | **done** | `migrations/0001_init.sql` is an exact copy of `docs/blueprint/04-database.sql`. `0002_runtime_policies_and_grants.sql` is my addition (see note below). `db::begin_tenant` sets `app.tenant_id`, `app.user_id` and `app.role`, all transaction-local. | `sec01_every_tenant_table_has_forced_rls_and_policy`, `sec02_cross_tenant_reads_and_writes_are_blocked` |
| NX-006 auth | **done** | argon2id (m=19456, t=2, p=1); opaque sessions stored as sha256, 30-day sliding window; `nx_session` HttpOnly cookie plus `nx_csrf` double-submit; bearer tokens; uniform 401 | `sec06_signup_login_session_cookie_csrf_logout`, `sec06_sliding_expiry_renews_when_less_than_7_days_left`, `argon2id_roundtrip_and_params` |
| NX-007 legacy PBKDF2 upgrade | **done** | Verifies the live worker's PBKDF2-SHA256 (100k iterations, hex salt), then re-hashes to argon2id | `legacy_pbkdf2_matches_live_algorithm` (known-answer test), `sec07_legacy_pbkdf2_login_upgrades_to_argon2id` |
| NX-008 password reset + notifications | **done** | Reset request always returns 202. Tokens are single-use, last 1 h and are stored hashed. Confirming a reset revokes all sessions. `Mailer` trait with `log`, `smtp_dev` (mailpit) and `memory` implementations. | `nx008_password_reset_single_use_and_revokes_sessions`. The real email provider is an **open decision**: `EMAIL_PROVIDER` takes any other value as an error. |
| NX-009 tenancy + RBAC | **done** | owner/admin/member/viewer `allowed()` matrix; `GET`/`PATCH /tenant`, members, audit-log, `PUT /me/active-tenant` | `rbac_matrix_matches_blueprint`, `sec04_roles_enforced_on_tenant_settings_and_audit_log` |
| NX-010 audit log | **done** | `audit::record` with secret-key redaction. `audit_log` is append-only (UPDATE, DELETE and TRUNCATE revoked). Covers signup, login, login_failed, tenant.updated, password_reset, approval.*, tool_call.denied. | `redacts_secret_like_keys`; audit assertions inside the SEC-04, SEC-06 and SEC-08 tests |
| NX-011 outbox + relay + streams + DLQ | **done** | Outbox written in the same transaction as the change. Relay uses `SKIP LOCKED`, `XADD MAXLEN ~1M` and polls every 250 ms. Consumer groups re-claim idle messages (`XCLAIM`); after 5 deliveries a message goes to `<stream>:dlq`. Dedupe uses `processed_events`. Metric `outbox_lag_seconds`. | `auto01_auto02_at_least_once_with_dedupe`, `auto03_poison_event_goes_to_dlq_others_continue`, `outbox_lag_metric_and_endpoint`; plus the smoke run |
| NX-012 rate limit | **done** | Redis sliding window (with an in-memory fallback), keyed per IP and per email for login, and also applied to signup and reset | `nx012_eleventh_login_attempt_gets_429_with_retry_after`, `memory_limiter_blocks_after_max`; plus the smoke run |
| NX-013 Approval Center | **done** | `request` (one pending approval per subject + action, else 409), list, get and decide. Deciding requires owner/admin and a re-auth within 15 min (403 `reauth_required`). The digest is checked in constant time (409). Approvals expire after 7 days (scheduler role, every 60 s) and emit `approval.expired`. | `sec08_decision_rules`, `sec08_expired_approval_cannot_be_decided` |
| NX-014 agent-runtime skeleton | **done** (skeleton) | See the agent-runtime note below. | 24 pytest tests: registry, schemas, LLM adapters, runner retry and claims, tools client, workflows, app, and the consumer against real Redis |
| NX-015 Tool Gateway + internal API | **done** (Phase 0 tools) | See the Tool Gateway note below. | `sec09_gateway_allow_list_tenant_scope_budget`, `sec09_tool_call_count_budget_and_approval_autonomy`, `internal_child_runs_result_and_heartbeat`, `internal_api_disabled_without_token`, `may_spawn_matches_agent_yaml`, `pii_and_preview` |
| NX-016 apps/web skeleton | **partial** | See the web note below. | `next build` passes; the curl-based smoke covers RTL/LTR, signup → `/me` → logout through the proxy, and identical ar/en catalog keys. **Missing:** the Playwright E2E and the 390/1366 screenshot checks (Playwright is not installed here; ticket NX-110 / e2e job). Tailwind 4 and shadcn/ui are not added yet. Styling is plain CSS on the design tokens. |
| NX-017 OpenAPI generation + CI diff | **partial** | CI fails if core-api serves a route that is missing from `docs/blueprint/openapi.yaml`, or if the generated TS client differs from the contract. | Route check run locally, including a negative test. **Not done:** utoipa-generated OpenAPI from Rust handlers. Today the YAML is hand-maintained and implementation drift is caught by the route table. |
| NX-018 deploy pipeline | **partial / unverified** | Dockerfiles in `infrastructure/docker/` (core-api, agent-runtime, web); `infrastructure/ci/github-workflows/deploy.yml` (tag → GHCR images; staging and production jobs gated by repo variables, production behind manual environment approval); `nexora-core migrate` runs as a separate step before boot | **Nothing built or deployed**: there is no Docker here, and hosting is an **open decision**. No deploy was attempted, and nothing touches the live Cloudflare worker or D1. |

### Ticket notes

**NX-001.** Basics in place: Cargo workspace, `rust-toolchain.toml`, pnpm 9 + turbo workspace, uv workspace (`pyproject.toml` + `uv.lock`), `Makefile`.
- Deviation: the deployed bundle `src/index.js` and `src/index.js.map` (3.4 MB) stay at the repo root. They are pinned by `legacy/worker/ROOT_BUNDLE.sha256`, not duplicated.
- The `git mv` into `legacy/worker/` is left for after merge (see `legacy/worker/README.md`).

**NX-002.** The `app` profile runs core-migrate → core-api, plus agent-runtime and web.

**NX-005.** `0002_runtime_policies_and_grants.sql` adds:
- the `app.current_user_id()` function;
- RLS policies for membership self-read, the scheduler and the gateway lookup;
- the role grants that 0001 leaves to the deployer.

**NX-014.** What the agent-runtime skeleton contains:
- FastAPI `/healthz` and `/metrics`.
- A Redis Streams consumer: group `agent-runtime`, dispatch by topic, `SET NX` dedupe, DLQ.
- A skill registry that loads all 4 skills and resolves `id@^1`.
- A skill runner: untrusted-content wrapping, JSON Schema validation, one retry, a claims filter, and LLM usage recorded through the gateway.
- LLM providers: `fake` (default) and `openai_compat`, both env-driven, with a tier router that falls back after 2 retryable failures.
- An internal tools client.
- Deterministic orchestrator workflow plans for `analysis_job.audited`, `plan.requested` and `site_draft.requested`.
- The `nexora-agents skills` / `nexora-agents evals --skill` CLI.

Limits:
- Dispatch only *plans* steps; real execution needs the Phase 1 producers.
- Eval cases are reported as `skipped` because the `fixtures/*.json` files they reference come with Phase 1.

**NX-015.** Internal API (`/internal/v1`):
- Bearer token check that fails closed when `INTERNAL_API_TOKEN` is unset.
- `X-Agent-Run-Id` header.
- Child runs: `may_spawn` check, and the child's budget and deadline must fit inside the parent's (else 402).
- start, result (a second call is 409), heartbeat.

Gateway order: auth → allow-list → args → budget → execute → record (sha256 digest + redacted preview).

Tools implemented: `data.read` (tenant-scoped, PII stripped), `approval.request` (autonomy level 2 only) and `llm.complete` (usage accounting). The other tools return "not implemented (Phase 1)".

**NX-016.** What the web skeleton contains:
- Next.js 15 and next-intl: `ar` is the default and RTL, `en` is LTR.
- Pages: home, signup, login, dashboard (`/me` and pending approvals).
- A runtime `/v1/*` proxy route, so `API_ORIGIN` is not baked in at build time.
- `@nexora/api-client`: openapi-typescript types generated from `docs/blueprint/openapi.yaml`, plus an `openapi-fetch` client that sends the CSRF header automatically.
- `@nexora/design-system` tokens, `@nexora/i18n` catalogs, `@nexora/shared-types` contract enums.

## Open decisions kept configurable (no hardcoded choice)

| Decision | How it is selected |
|---|---|
| Domain | `APP_BASE_URL`, `SESSION_COOKIE_DOMAIN`, `API_ORIGIN` |
| Hosting | Docker images plus env vars. The deploy jobs are gated off until a host is chosen. |
| AI provider | `LLM_PROVIDER_<TIER>=<kind>:<model>[@name]`, `LLM_BASE_URL_<NAME>`, `LLM_API_KEY_<NAME>`. The default is `fake:fake-1`. `openai_compat` works with any OpenAI-compatible endpoint. Pricing is in `llm/pricing.yaml`. |
| Email provider | `EMAIL_PROVIDER=log` (default) / `smtp_dev` / `memory` behind the `Mailer` trait. A real provider means adding one adapter. |
| Billing | Not in v1; nothing is wired. |
| Captcha (Turnstile) | `captcha_token` is accepted but **not verified** yet. `TURNSTILE_SECRET` is reserved. |

All variable names are in `config/env.example` (names only). There are no secrets in the code. The only literals are clearly fake test/CI values: `test-internal-token-not-a-secret`, `ci-only-not-a-secret` and `k-test`, which are allow-listed in `.gitleaks.toml`.

## Known gaps, deviations and follow-ups

- **Password policy.** A small built-in common-password list, plus an optional `COMMON_PASSWORDS_FILE`. The blueprint's top-10k list is not bundled.
- **SQLx queries.** They are runtime (non-macro) queries, so `cargo sqlx prepare --check` from 01 §5 does not apply. Correctness comes from the integration tests on real Postgres.
- **Migration bug found and fixed.** `SET search_path` inside 0001 leaked into sqlx's bookkeeping, so a second `migrate` re-applied 0001. `db::migrate` now uses its own pool. The harness and CI both migrate twice, and a test asserts `_sqlx_migrations` exists only in `public`.
- **Phase 1 items.** Heartbeat → SSE progress stream, and the remaining gateway tools (web.fetch_page, audit.*, report/plan/site saves, qa.check_site).
- **Root `.gitignore` belongs to the legacy repo, so it was not modified.** `target/` should be added to it at merge time. `node_modules/` is already covered, `.venv` ignores itself, and `apps/web/.gitignore` covers `.next/`.
- **Workflows not active yet**: they must be moved to `.github/workflows/` by someone whose token has the `workflows` permission.
- **Path collisions** with the existing repo root (README.md, .gitignore, docs/, tools/) are handled in `README.monorepo.md`.
