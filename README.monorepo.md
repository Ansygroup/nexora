# NEXORA v2 monorepo (Phase 0 foundation)

This branch adds the new NEXORA platform next to the existing live-worker files. **Nothing existing was modified or moved.**

The architecture follows `docs/blueprint/` (already on `main`). Ticket-by-ticket status and how each was verified are in `STATUS.md`.

```
apps/web                 Next.js 15 + next-intl (ar RTL default, en)
services/core-api        Rust Axum modular monolith (binary nexora-core: serve | migrate | routes)
services/agent-runtime   Python 3.12 FastAPI + Redis Streams consumer + skill runner
crates/nexora-types      shared Rust contract types
packages/*               api-client (generated from docs/blueprint/openapi.yaml), shared-types, design-system, i18n
agents/ skills/ schemas/ agent definitions, versioned skills, JSON Schemas
infrastructure/          compose/ (docker-compose.yml + initdb), docker/ (Dockerfiles), ci/github-workflows/ (CI + deploy, to be moved to .github/workflows)
legacy/worker/           byte-identical copy of the live worker sources (reference only, never deployed from here)
scripts/                 local-services.sh (Postgres+Redis without Docker), smoke-e2e.sh, check-openapi-routes.py
config/env.example       every environment variable name (no values)
```

## Quick start

```bash
make services        # or: docker compose -f infrastructure/compose/docker-compose.yml up -d postgres redis mailpit
pnpm install && uv sync
make lint test build
make smoke           # end-to-end: migrate x2, core-api, web proxy, signup/login/CSRF/logout, 429, outbox relay
```

## Naming collisions with the existing repo root

| Wanted (blueprint) | Exists already | Used instead |
|---|---|---|
| `README.md` | live worker README | `README.monorepo.md` (this file) |
| `.gitignore` | live worker ignore list | left untouched; nested `.gitignore` files. Add `target/` to the root file when merging. |
| `.env.example` | root `.gitignore` ignores `.env*` | `config/env.example` |
| `docs/blueprint/` | identical blueprint already on `main` | not re-pushed; code references `docs/blueprint/openapi.yaml` on `main` |
| `tools/` | blueprint validation tools on `main` | new scripts go in `scripts/` |
| `.github/workflows/*.yml` | GitHub App lacks `workflows` permission (push returned 403) | `infrastructure/ci/github-workflows/` — move with one `git mv` |
| move live code to `legacy/worker/` | `src/`, `source/`, `wrangler.jsonc`, `schema.sql` | copied (sources) and pinned by sha256 (bundle); the actual `git mv` is a follow-up after merge |
