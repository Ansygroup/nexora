-- NX-002: runtime database roles (02-core-api §2, 04-database §4).
-- Idempotent. Created by infrastructure, NOT by migrations.
-- Passwords are NOT set here (no secrets in git): set them from your secret manager, e.g.
--   ALTER ROLE nexora_app PASSWORD :'app_password';   (see 01_passwords.sh for docker-compose)
DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nexora_app') THEN
    CREATE ROLE nexora_app LOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE;
  END IF;
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nexora_worker') THEN
    CREATE ROLE nexora_worker LOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE;
  END IF;
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nexora_admin') THEN
    CREATE ROLE nexora_admin LOGIN NOSUPERUSER BYPASSRLS NOCREATEDB NOCREATEROLE;
  END IF;
END $$;
-- Belt and braces: make sure runtime roles never bypass RLS even if they pre-existed.
ALTER ROLE nexora_app NOBYPASSRLS NOSUPERUSER;
ALTER ROLE nexora_worker NOBYPASSRLS NOSUPERUSER;
