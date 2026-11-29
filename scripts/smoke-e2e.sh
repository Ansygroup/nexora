#!/usr/bin/env bash
# Local end-to-end smoke: fresh db -> migrate twice -> core-api -> web (next start) proxy -> signup/me/csrf/logout,
# 11th login = 429, outbox -> Redis stream. Needs scripts/local-services.sh start, cargo build, apps/web built.
set -euo pipefail
cd "$(dirname "$0")/.."
PG=${PG_BIN:-$HOME/.local/nexora-tools/pg/bin}
PORT_PG=${PORT_PG:-55432}
CORE_PORT=${CORE_PORT:-18080}
WEB_PORT=${WEB_PORT:-13000}
"$PG/psql" -h 127.0.0.1 -p "$PORT_PG" -U nexora_owner -d postgres -qc "DROP DATABASE IF EXISTS nexora_smoke" -c "CREATE DATABASE nexora_smoke"
export DATABASE_URL=postgres://nexora_app@127.0.0.1:$PORT_PG/nexora_smoke
export DATABASE_URL_WORKER=postgres://nexora_worker@127.0.0.1:$PORT_PG/nexora_smoke
export DATABASE_URL_MIGRATE=postgres://nexora_owner@127.0.0.1:$PORT_PG/nexora_smoke
export REDIS_URL=redis://127.0.0.1:${PORT_REDIS:-56379} BIND_ADDR=127.0.0.1:$CORE_PORT COOKIE_SECURE=false RUST_LOG=${RUST_LOG:-warn}
export EVENTS_STREAM=nexora:smoke:$$ RATE_LIMIT_PREFIX=rl-smoke-$$
./target/debug/nexora-core migrate
./target/debug/nexora-core migrate   # second run must be a no-op
./target/debug/nexora-core serve >/tmp/nexora-core-smoke.log 2>&1 &
CORE=$!
(cd apps/web && API_ORIGIN=http://127.0.0.1:$CORE_PORT NEXT_TELEMETRY_DISABLED=1 exec node_modules/.bin/next start -p "$WEB_PORT" >/tmp/nexora-web-smoke.log 2>&1) &
WEB=$!
trap 'kill $CORE $WEB 2>/dev/null || true' EXIT
for _ in $(seq 1 60); do curl -sf --max-time 5 "http://127.0.0.1:$WEB_PORT/ar" >/dev/null 2>&1 && curl -sf --max-time 5 "http://127.0.0.1:$CORE_PORT/readyz" >/dev/null && break; sleep 1; done
W=http://127.0.0.1:$WEB_PORT
fail() { echo "FAIL: $*"; exit 1; }
expect() { [ "$1" = "$2" ] || fail "$3: got $1 want $2"; echo "ok  $3 ($1)"; }
expect "$(curl -s --max-time 15 -o /dev/null -w '%{http_code}' $W/)" 307 "/ redirects to default locale"
curl -s --max-time 15 $W/ar/signup | grep -q '<html lang="ar" dir="rtl">' || fail "ar not RTL"; echo "ok  /ar/signup is lang=ar dir=rtl"
curl -s --max-time 15 $W/en/login | grep -q '<html lang="en" dir="ltr">' || fail "en not LTR"; echo "ok  /en/login is lang=en dir=ltr"
J=$(mktemp); E="smoke-$$-$(date +%s)@example.com"
expect "$(curl -s --max-time 15 -c $J -o /tmp/nx-su.json -w '%{http_code}' -H 'content-type: application/json' \
  -d "{\"email\":\"$E\",\"password\":\"correct horse battery 9\",\"tenant_name\":\"شركة التجربة\",\"tenant_kind\":\"business\",\"locale\":\"ar\"}" $W/v1/auth/signup)" 201 "signup via web proxy"
expect "$(curl -s --max-time 15 -b $J -o /dev/null -w '%{http_code}' $W/v1/me)" 200 "GET /me with cookie"
expect "$(curl -s --max-time 15 -b $J -o /dev/null -w '%{http_code}' "$W/v1/approvals?status=pending")" 200 "GET /approvals"
expect "$(curl -s --max-time 15 -b $J -o /dev/null -w '%{http_code}' -X POST $W/v1/auth/logout)" 403 "logout without CSRF header"
CS=$(awk '$6=="nx_csrf"{print $7}' $J)
expect "$(curl -s --max-time 15 -b $J -o /dev/null -w '%{http_code}' -X POST -H "x-csrf-token: $CS" $W/v1/auth/logout)" 204 "logout with CSRF header"
expect "$(curl -s --max-time 15 -b $J -o /dev/null -w '%{http_code}' $W/v1/me)" 401 "GET /me after logout"
for i in $(seq 1 11); do
  c=$(curl -s --max-time 15 -o /dev/null -D /tmp/nx-h -w '%{http_code}' -H 'content-type: application/json' -d "{\"email\":\"$E\",\"password\":\"wrong-password-xx\"}" http://127.0.0.1:$CORE_PORT/v1/auth/login)
done
expect "$c" 429 "11th login attempt"
grep -qi '^retry-after:' /tmp/nx-h || fail "no Retry-After"; echo "ok  Retry-After present"
# signup emits no domain event (by design); insert one outbox row like a producer would and watch the relay
TID=$(python3 -c "import json;print(json.load(open('/tmp/nx-su.json'))['me']['tenant']['id'])")
"$PG/psql" -h 127.0.0.1 -p "$PORT_PG" -U nexora_owner -d nexora_smoke -qc \
  "INSERT INTO app.outbox_events (event_id, tenant_id, topic, aggregate_type, aggregate_id, payload) VALUES (gen_random_uuid(), '$TID', 'project.created', 'project', gen_random_uuid(), '{}')"
sleep 2
N=$("$HOME/.local/nexora-tools/bin/redis-cli" -p "${PORT_REDIS:-56379}" XLEN "$EVENTS_STREAM")
[ "$N" -ge 1 ] || fail "outbox relay published nothing"; echo "ok  outbox relay published $N event(s) to $EVENTS_STREAM"
"$HOME/.local/nexora-tools/bin/redis-cli" -p "${PORT_REDIS:-56379}" DEL "$EVENTS_STREAM" >/dev/null
echo "SMOKE OK"
