# syntax=docker/dockerfile:1
FROM python:3.12-slim
COPY --from=ghcr.io/astral-sh/uv:0.5 /uv /usr/local/bin/uv
WORKDIR /app
COPY pyproject.toml uv.lock ./
COPY services/agent-runtime services/agent-runtime
COPY skills skills
COPY agents agents
COPY schemas schemas
RUN uv sync --frozen --no-dev --package nexora-agents && useradd -r -u 10001 nexora
USER nexora
ENV SKILLS_DIR=/app/skills AGENTS_DIR=/app/agents SCHEMAS_DIR=/app/schemas
EXPOSE 8090
CMD ["/app/.venv/bin/python", "-m", "nexora_agents.main"]
