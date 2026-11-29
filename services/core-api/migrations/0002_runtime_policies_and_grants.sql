-- 0002 — runtime policies & grants (Phase 0).
-- Additions to 0001_init.sql (= docs/blueprint/04-database.sql) needed by Phase 0 code paths.
-- Every new policy is narrow and opt-in through a per-transaction setting, same pattern as
-- the blueprint's `outbox_relay` policy. Fail closed: without the setting, nothing extra is visible.

SET search_path = app, public;

-- Current user from the per-transaction setting (auth module sets it for /me, login, tenant switch).
CREATE OR REPLACE FUNCTION app.current_user_id() RETURNS uuid
LANGUAGE sql STABLE AS $$
  SELECT NULLIF(current_setting('app.user_id', true), '')::uuid
$$;

-- A signed-in user can list *their own* memberships across tenants (needed to pick the
-- active tenant at login and for GET /me memberships[]). Read-only, own rows only.
CREATE POLICY member_self_read ON app.memberships FOR SELECT
  USING (user_id = app.current_user_id());

-- ...and the names of the tenants they belong to.
CREATE POLICY tenant_member_read ON app.tenants FOR SELECT
  USING (EXISTS (SELECT 1 FROM app.memberships m
                 WHERE m.tenant_id = tenants.id AND m.user_id = app.current_user_id()));

-- Approval expiry scheduler (02 §5): runs as nexora_worker with app.role = 'scheduler'.
CREATE POLICY approvals_scheduler ON app.approvals FOR ALL TO nexora_worker
  USING (current_setting('app.role', true) = 'scheduler')
  WITH CHECK (current_setting('app.role', true) = 'scheduler');

-- Tool Gateway / internal API (03 §4): the run's tenant is read from agent_runs, not from the
-- request, so the lookup by id happens before app.tenant_id is known.
CREATE POLICY agent_runs_gateway_lookup ON app.agent_runs FOR SELECT TO nexora_worker
  USING (current_setting('app.role', true) = 'agent_gateway');

-- Grants (04 §4). Roles are created by infrastructure (infrastructure/compose/initdb/00_roles.sql);
-- this block is a no-op for roles that do not exist yet. Re-run `make grants` after creating roles.
DO $$
DECLARE r text;
BEGIN
  FOREACH r IN ARRAY ARRAY['nexora_app','nexora_worker'] LOOP
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = r) THEN
      EXECUTE format('GRANT USAGE ON SCHEMA app TO %I', r);
      EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA app TO %I', r);
      EXECUTE format('GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA app TO %I', r);
      EXECUTE format('GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA app TO %I', r);
      EXECUTE format('REVOKE UPDATE, DELETE, TRUNCATE ON app.audit_log FROM %I', r);
      -- /readyz checks that every migration is applied
      IF to_regclass('public._sqlx_migrations') IS NOT NULL THEN
        EXECUTE format('GRANT SELECT ON public._sqlx_migrations TO %I', r);
      END IF;
    END IF;
  END LOOP;
  IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nexora_admin') THEN
    GRANT USAGE ON SCHEMA app TO nexora_admin;
    GRANT SELECT ON ALL TABLES IN SCHEMA app TO nexora_admin;
  END IF;
END $$;
