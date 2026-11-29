# NEXORA monorepo (01-repo-structure §3). Docker is optional: `make services` runs Postgres+Redis natively.
SHELL := /bin/bash
COMPOSE := docker compose -f infrastructure/compose/docker-compose.yml
export NEXORA_TEST_DATABASE_URL ?= postgres://nexora_owner@127.0.0.1:55432/postgres
export NEXORA_TEST_REDIS_URL ?= redis://127.0.0.1:56379

.PHONY: dev services services-stop migrate gen test test-rust test-python test-web lint build openapi-check smoke evals

dev:            ## docker stack (deps) + all apps in watch mode
	$(COMPOSE) up -d postgres redis minio mailpit
	cargo run -p nexora-core -- serve & uv run --package nexora-agents python -m nexora_agents.main & pnpm --filter web dev

services:       ## no-docker Postgres 16 (:55432) + Redis 7 (:56379) for tests
	scripts/local-services.sh start
services-stop:
	scripts/local-services.sh stop

migrate:
	cargo run -p nexora-core -- migrate

gen:            ## regenerate the TS api-client from docs/blueprint/openapi.yaml
	pnpm --filter @nexora/api-client gen

test: test-rust test-python test-web
test-rust:
	cargo test --workspace -- --test-threads=4
test-python:
	uv run --package nexora-agents pytest services/agent-runtime
test-web:
	pnpm -r --if-present test

lint:
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings
	uv run ruff check services/agent-runtime
	uv run ruff format --check services/agent-runtime
	pnpm -r typecheck

build:
	cargo build --workspace
	pnpm --filter web build

openapi-check:  ## NX-017: implemented routes ⊆ openapi.yaml, generated client up to date
	cargo run -q -p nexora-core -- routes > /tmp/nexora-routes.txt
	python3 scripts/check-openapi-routes.py /tmp/nexora-routes.txt
	pnpm --filter @nexora/api-client gen && git diff --exit-code packages/api-client/src/generated

smoke:          ## end-to-end smoke against local services (needs `make services build`)
	scripts/smoke-e2e.sh

evals:
	for s in business-intelligence competitor-research technical-seo website-design; do uv run nexora-agents evals --skill $$s || exit 1; done
