# 01 — هيكل المستودع والأدوات (Repo Structure & Tooling)

المستودع: **`Ansygroup/nexora`** (موجود، خاص). الكود الحي الحالي ينتقل إلى `legacy/worker/` في أول PR (لا يُحذف — هو مرجع اختبارات التطابق).

## 1. الشجرة

```
nexora/
├── apps/
│   ├── web/                    # Next.js 15 (App Router) — customer platform + landing + public scan
│   ├── agency/                 # placeholder (Phase 2+): README only
│   └── admin/                  # Next.js — platform admin (Phase 1: read-only views)
├── services/
│   ├── core-api/               # Rust — Axum modular monolith (binary: nexora-core)
│   │   ├── src/
│   │   ├── migrations/         # SQLx migrations (0001_init.sql = docs/blueprint/04-database.sql)
│   │   └── tests/
│   ├── agent-runtime/          # Python 3.12 — FastAPI + Redis Streams consumer
│   │   ├── nexora_agents/
│   │   └── tests/
│   └── site-host/              # Cloudflare Worker (TS) — serves published static sites from R2
├── crates/                     # shared Rust crates (in the cargo workspace)
│   ├── site-audit/             # port of legacy packages/site-audit (pure, no IO)
│   ├── safe-fetch/             # SSRF-safe HTTP fetch (validate_url, resolve_public_host, limits)
│   ├── nexora-types/           # shared domain types + serde (generates JSON Schemas via schemars)
│   └── site-builder/           # SiteSpec -> static bundle orchestration (calls templates build)
├── packages/                   # shared TS packages (pnpm workspace)
│   ├── ui/                     # shadcn/ui based components, RTL-ready
│   ├── design-system/          # tokens (colors, spacing, fonts), Tailwind preset
│   ├── api-client/             # generated from openapi.yaml (openapi-typescript + openapi-fetch)
│   ├── shared-types/           # TS types generated from JSON Schemas (agent contracts, SiteSpec)
│   ├── site-templates/         # Next.js static-export templates for generated sites (home, services, ...)
│   └── i18n/                   # ar/en message catalogs (shared by web, reports, site-templates)
├── agents/                     # agent definitions (YAML): role, allowed skills, child agents, budgets
│   ├── orchestrator/agent.yaml
│   ├── business/agent.yaml
│   ├── creative/agent.yaml
│   ├── growth/agent.yaml
│   ├── quality/agent.yaml
│   ├── revenue/agent.yaml      # stub (Phase 4)
│   └── operations/agent.yaml   # stub (Phase 5)
├── skills/                     # versioned skills (format: docs/blueprint/06-skills/README.md)
│   ├── business-intelligence/
│   ├── competitor-research/
│   ├── technical-seo/
│   └── website-design/
├── schemas/                    # JSON Schemas (agent-task, agent-result, tool-call, business-report)
├── workflows/                  # n8n exports (Phase 5; empty in v1)
├── infrastructure/
│   ├── docker/                 # Dockerfiles: core-api, agent-runtime, web
│   ├── compose/                # docker-compose.yml (local), docker-compose.prod.yml
│   ├── cloudflare/             # wrangler config for site-host, R2 bucket names
│   └── observability/          # otel-collector config, Grafana dashboards (JSON)
├── database/
│   ├── seeds/                  # dev seed data (public tenant, demo tenant)
│   └── migrate_d1/             # D1 -> Postgres migration script + fixtures
├── tests/
│   ├── e2e/                    # Playwright (web journeys, RTL screenshots)
│   ├── parity/                 # site-audit JS vs Rust golden fixtures
│   ├── load/                   # k6 scripts
│   └── fixtures/               # HTML pages, page_audit/report JSON used by evals and tests
├── legacy/
│   └── worker/                 # current live Cloudflare Worker (moved from repo root)
├── docs/
│   └── blueprint/              # this blueprint
├── Cargo.toml                  # cargo workspace
├── pnpm-workspace.yaml
├── turbo.json
├── pyproject.toml              # uv workspace root (agent-runtime member)
├── .github/workflows/
└── Makefile                    # make dev | test | lint | gen
```

## 2. الأدوات والإصدارات

| المجال | الأداة | الإصدار المثبت |
|---|---|---|
| Rust | `rustup` toolchain عبر `rust-toolchain.toml` | stable 1.83+ |
| Rust crates الأساسية | axum 0.8, tokio 1, sqlx 0.8 (postgres, uuid, time, json, macros), serde, tower-http, tracing, utoipa 5, argon2, redis (tokio-comp, streams), reqwest (rustls), scraper/html5ever, schemars, thiserror, uuid (v7) | مثبتة في `Cargo.lock` |
| Node | Node 22 LTS + **pnpm 9** + **turbo** | `packageManager` في package.json |
| Web | Next.js 15, React 19, TypeScript 5, Tailwind 4, shadcn/ui, Motion, next-intl | |
| Python | **uv** + Python 3.12; FastAPI, Pydantic v2, redis-py, httpx, jsonschema, opentelemetry | `uv.lock` |
| DB | PostgreSQL 16 | |
| Cache/Queue | Redis 7 (Streams) | |
| E2E | Playwright | |
| Load | k6 | |

## 3. أوامر التطوير (Makefile)

```make
dev:        docker compose -f infrastructure/compose/docker-compose.yml up -d postgres redis minio mailpit
            cargo run -p nexora-core & uv run --package agent-runtime nexora-agents & pnpm --filter web dev
migrate:    sqlx migrate run --source services/core-api/migrations
gen:        cargo run -p nexora-core -- openapi > docs/blueprint/openapi.generated.yaml   # utoipa
            pnpm --filter api-client gen && pnpm --filter shared-types gen
test:       cargo test --workspace && uv run pytest && pnpm turbo test
lint:       cargo fmt --check && cargo clippy -- -D warnings && uv run ruff check && pnpm turbo lint
evals:      uv run nexora-agents evals --all --threshold-from-skill
```

## 4. docker-compose للتطوير المحلي

`infrastructure/compose/docker-compose.yml`:

```yaml
services:
  postgres:
    image: postgres:16
    environment:
      POSTGRES_USER: nexora_owner
      POSTGRES_PASSWORD: dev-only-password
      POSTGRES_DB: nexora
    ports: ["5432:5432"]
    volumes: ["pg:/var/lib/postgresql/data", "./initdb:/docker-entrypoint-initdb.d:ro"]  # creates nexora_app/nexora_worker/nexora_admin roles
  redis:
    image: redis:7
    ports: ["6379:6379"]
  minio:                       # S3-compatible stand-in for Cloudflare R2
    image: minio/minio
    command: server /data --console-address :9001
    ports: ["9000:9000", "9001:9001"]
  mailpit:                     # catches outgoing email in dev
    image: axllent/mailpit
    ports: ["8025:8025", "1025:1025"]
  chromium:                    # PDF rendering + QA screenshots
    image: ghcr.io/browserless/chromium
    ports: ["3001:3000"]
  n8n:                         # optional, profile "automation" (not on the MVP critical path)
    image: n8nio/n8n
    profiles: ["automation"]
    ports: ["5678:5678"]
volumes: { pg: {} }
```

متغيرات البيئة (أسماء فقط — القيم في `.env` محلي غير مرفوع، وفي secret manager للإنتاج):
`DATABASE_URL` (nexora_app)، `DATABASE_URL_WORKER`، `REDIS_URL`، `S3_ENDPOINT`، `S3_BUCKET_REPORTS`، `S3_BUCKET_SITES`، `S3_ACCESS_KEY_ID`، `S3_SECRET_ACCESS_KEY`، `INTERNAL_API_TOKEN` (core ↔ agent-runtime)، `SESSION_COOKIE_DOMAIN`، `TURNSTILE_SECRET`، `EMAIL_PROVIDER`، `EMAIL_API_KEY`، `EMAIL_FROM`، `LLM_PROVIDER_<TIER>`، `LLM_API_KEY_<PROVIDER>`، `CHROMIUM_WS_URL`، `SITES_DOMAIN`، `OTEL_EXPORTER_OTLP_ENDPOINT`.

> **ممنوع** رفع أي `.env` إلى git (درس من مستودع `awra-studio`). CI يشغّل `gitleaks` على كل PR.

## 5. CI — GitHub Actions

`.github/workflows/ci.yml` (على كل PR و push إلى main):

| Job | الخطوات | يفشل إذا |
|---|---|---|
| `rust` | fmt, clippy `-D warnings`, `cargo test --workspace` مع service Postgres 16 + Redis 7، `sqlx migrate run`، `cargo sqlx prepare --check` | أي فشل |
| `parity` | Node يشغّل `legacy/worker` site-audit على `tests/fixtures/html/*` → JSON؛ Rust يشغّل نفس الملفات؛ مقارنة | أي اختلاف في score/grade/issues/checks |
| `openapi` | `cargo run -- openapi` ثم diff مع `docs/blueprint/openapi.yaml` (normalized)، ثم `openapi-spec-validator` | العقد اختلف بدون تحديث الملف |
| `python` | `uv sync`, ruff, mypy, pytest | |
| `evals` | تشغيل evals لكل مهارة تغيّرت (`skills/**`) بمزود نموذج حقيقي في **staging budget** (حد 2$ لكل تشغيل CI) | أقل من `pass_threshold` |
| `web` | pnpm install, lint, typecheck, unit (vitest), build | |
| `e2e` | compose كامل + Playwright (journeys + لقطات RTL 390px/1366px) | |
| `security` | `gitleaks`، `cargo audit`، `pnpm audit --prod`، `pip-audit` | ثغرة high/critical أو سر مكشوف |

`.github/workflows/deploy.yml` (Phase 0 نهاية): عند tag `v*` → build images → push إلى GHCR → deploy إلى staging تلقائياً، إلى production **بموافقة يدوية** (GitHub environment protection). `site-host` يُنشر بـ `wrangler deploy` من CI بـ API token مقيد بـ Workers فقط.

## 6. قواعد الفروع
- `main` محمي: PR + CI أخضر + مراجعة واحدة.
- Conventional commits (`feat(core): ...`).
- كل تغيير في `skills/*` يرفع الإصدار في frontmatter + `CHANGELOG.md`.
