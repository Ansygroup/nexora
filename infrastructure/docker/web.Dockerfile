# syntax=docker/dockerfile:1
FROM node:22-bookworm-slim
RUN corepack enable
WORKDIR /src
COPY . .
RUN pnpm install --frozen-lockfile && pnpm --filter web build
ENV NODE_ENV=production NEXT_TELEMETRY_DISABLED=1
USER node
EXPOSE 3000
# API_ORIGIN is read at runtime by the /v1 proxy route (src/app/v1/[...path]/route.ts)
CMD ["pnpm", "--filter", "web", "start"]
