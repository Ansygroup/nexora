#!/usr/bin/env bash
# docker-compose only: set role passwords from env (values come from your local .env, never git).
set -euo pipefail
for r in app worker admin; do
  var="NEXORA_$(echo $r | tr a-z A-Z)_DB_PASSWORD"
  val="${!var:-}"
  if [ -n "$val" ]; then
    psql -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" -v pw="$val" -c "ALTER ROLE nexora_$r PASSWORD :'pw'"
  fi
done
