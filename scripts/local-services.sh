#!/usr/bin/env bash
# Start/stop a local PostgreSQL 16 + Redis 7 WITHOUT docker (for sandboxes/CI-less dev).
# Uses binaries from $NEXORA_TOOLS (default ~/.local/nexora-tools): pg/bin/*, bin/redis-server.
# Dev only: postgres listens on 127.0.0.1 with trust auth. Never use this for production.
set -euo pipefail
TOOLS="${NEXORA_TOOLS:-$HOME/.local/nexora-tools}"
PGBIN="$TOOLS/pg/bin"
DATA="${NEXORA_PGDATA:-/var/tmp/nexora-pgdata}"
# postgres refuses to run as root: in root sandboxes run it as an unprivileged user.
RUN=()
if [ "$(id -u)" = 0 ]; then
  id nexorapg >/dev/null 2>&1 || useradd -M -g nogroup -s /usr/sbin/nologin nexorapg
  RUN=(runuser -u nexorapg --)
  # the unprivileged user may not be able to read $TOOLS (home dir perms): run from a world-readable copy
  if [ ! -x /var/tmp/nexora-tools/pgserver/pginstall/bin/postgres ]; then
    mkdir -p /var/tmp/nexora-tools && cp -r "$TOOLS/pgserver" "$TOOLS/pgserver.libs" /var/tmp/nexora-tools/
    chmod -R a+rX /var/tmp/nexora-tools
  fi
  PGBIN=/var/tmp/nexora-tools/pgserver/pginstall/bin
fi
PGPORT="${NEXORA_PGPORT:-55432}"
RPORT="${NEXORA_REDIS_PORT:-56379}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
case "${1:-start}" in
  start)
    if [ ! -d "$DATA" ]; then
      mkdir -p "$DATA"; [ ${#RUN[@]} -gt 0 ] && chown nexorapg "$DATA"; chmod 700 "$DATA"
      "${RUN[@]}" "$PGBIN/initdb" -D "$DATA" -U nexora_owner --auth=trust -E UTF8 --locale=C >/dev/null
    fi
    if ! "${RUN[@]}" "$PGBIN/pg_ctl" -D "$DATA" status >/dev/null 2>&1; then
      "${RUN[@]}" "$PGBIN/pg_ctl" -D "$DATA" -o "-p $PGPORT -k /tmp -c listen_addresses=127.0.0.1" -l "$DATA/pg.log" -w start >/dev/null
    fi
    "$PGBIN/psql" -h 127.0.0.1 -p "$PGPORT" -U nexora_owner -d postgres -qtAc "SELECT 1 FROM pg_database WHERE datname='nexora'" | grep -q 1 \
      || "$PGBIN/createdb" -h 127.0.0.1 -p "$PGPORT" -U nexora_owner nexora
    "$PGBIN/psql" -h 127.0.0.1 -p "$PGPORT" -U nexora_owner -d nexora -q -v ON_ERROR_STOP=1 -f "$ROOT/infrastructure/compose/initdb/00_roles.sql"
    if ! "$TOOLS/bin/redis-cli" -p "$RPORT" ping >/dev/null 2>&1; then
      "$TOOLS/bin/redis-server" --port "$RPORT" --bind 127.0.0.1 --save "" --appendonly no --daemonize yes --logfile "$TOOLS/redis.log"
    fi
    echo "postgres://nexora_owner@127.0.0.1:$PGPORT/nexora"
    echo "redis://127.0.0.1:$RPORT"
    ;;
  stop)
    "${RUN[@]}" "$PGBIN/pg_ctl" -D "$DATA" -m fast stop || true
    "$TOOLS/bin/redis-cli" -p "$RPORT" shutdown nosave || true
    ;;
  *) echo "usage: $0 start|stop"; exit 2;;
esac
