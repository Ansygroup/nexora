-- NEXORA (D1: nexora)
-- Schema read from the live D1 database on 2026-11-29 (structure only, no data).

CREATE TABLE IF NOT EXISTS agent_runs (
  id TEXT PRIMARY KEY,
  tenant_id TEXT REFERENCES tenants(id),
  agent TEXT NOT NULL,                           -- e.g. business-analyst
  skill TEXT NOT NULL,                           -- e.g. business-intelligence@1.0.0
  status TEXT NOT NULL DEFAULT 'done',           -- done | failed
  input_json TEXT NOT NULL DEFAULT '{}',
  output_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS alerts (
  id TEXT PRIMARY KEY,
  tenant_id TEXT NOT NULL REFERENCES tenants(id),
  monitor_id TEXT REFERENCES monitors(id),
  scan_id TEXT REFERENCES scans(id),
  kind TEXT NOT NULL,                            -- change | fetch_failed
  message TEXT NOT NULL,                         -- measured details only
  read_at TEXT,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS approvals (
  id TEXT PRIMARY KEY,
  tenant_id TEXT REFERENCES tenants(id),
  agent_run_id TEXT REFERENCES agent_runs(id),
  action TEXT NOT NULL,                          -- e.g. publish_site, send_campaign
  reason TEXT,
  impact TEXT,                                   -- data/cost the action would touch
  status TEXT NOT NULL DEFAULT 'pending',        -- pending | approved | rejected
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  decided_at TEXT,
  decided_by TEXT
);

CREATE TABLE IF NOT EXISTS audits (
  id TEXT PRIMARY KEY,
  scan_id TEXT NOT NULL REFERENCES scans(id),
  role TEXT NOT NULL DEFAULT 'main',             -- main | competitor
  url TEXT NOT NULL,
  domain TEXT NOT NULL,
  http_status INTEGER,
  metrics_json TEXT NOT NULL DEFAULT '{}',       -- ttfb, bytes, sitemap, robots...
  findings_json TEXT NOT NULL DEFAULT '{}',      -- auditHtml() output
  health_score INTEGER,
  gap_score INTEGER,
  grade TEXT,
  issues_json TEXT NOT NULL DEFAULT '[]',
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS businesses (
  id TEXT PRIMARY KEY,
  tenant_id TEXT NOT NULL REFERENCES tenants(id),
  name TEXT NOT NULL,
  website_url TEXT,
  industry TEXT,                                 -- detected (keyword heuristic) or declared
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS monitors (
  id TEXT PRIMARY KEY,
  tenant_id TEXT NOT NULL REFERENCES tenants(id),
  url TEXT NOT NULL,
  competitor_urls TEXT NOT NULL DEFAULT '[]',    -- JSON array, max 3
  active INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE (tenant_id, url)
);

CREATE TABLE IF NOT EXISTS password_resets (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  token_hash TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  used_at TEXT,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
, claim_id TEXT);

CREATE TABLE IF NOT EXISTS rate_limits (
  key TEXT NOT NULL,                             -- e.g. scan:anon:1.2.3.4 | scan:tenant:t_1 | auth:1.2.3.4
  window_start INTEGER NOT NULL,                 -- unix seconds, window-aligned
  count INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (key, window_start)
);

CREATE TABLE IF NOT EXISTS reports (
  id TEXT PRIMARY KEY,
  scan_id TEXT NOT NULL REFERENCES scans(id),
  report_json TEXT NOT NULL DEFAULT '{}',
  html TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS scans (
  id TEXT PRIMARY KEY,
  tenant_id TEXT REFERENCES tenants(id),         -- NULL allowed in the open MVP (no auth yet)
  business_id TEXT REFERENCES businesses(id),
  url TEXT NOT NULL,
  industry TEXT,
  status TEXT NOT NULL DEFAULT 'done',           -- done | failed
  error TEXT,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
, monitor_id TEXT REFERENCES monitors(id), report_key TEXT);

CREATE TABLE IF NOT EXISTS sessions (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id),
  tenant_id TEXT NOT NULL REFERENCES tenants(id),
  token_hash TEXT NOT NULL,                      -- sha256 of the bearer token
  expires_at TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS tenants (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  kind TEXT NOT NULL DEFAULT 'business',        -- business | agency
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS users (
  id TEXT PRIMARY KEY,
  tenant_id TEXT NOT NULL REFERENCES tenants(id),
  email TEXT NOT NULL,
  name TEXT,
  role TEXT NOT NULL DEFAULT 'owner',           -- owner | member | viewer
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
, password_hash TEXT, password_salt TEXT, email_alerts INTEGER NOT NULL DEFAULT 1);

CREATE INDEX IF NOT EXISTS idx_agent_runs_tenant ON agent_runs(tenant_id);

CREATE INDEX IF NOT EXISTS idx_alerts_tenant ON alerts(tenant_id);

CREATE INDEX IF NOT EXISTS idx_approvals_status ON approvals(status);

CREATE INDEX IF NOT EXISTS idx_audits_domain ON audits(domain);

CREATE INDEX IF NOT EXISTS idx_audits_scan ON audits(scan_id);

CREATE INDEX IF NOT EXISTS idx_monitors_active ON monitors(active);

CREATE INDEX IF NOT EXISTS idx_monitors_tenant ON monitors(tenant_id);

CREATE INDEX IF NOT EXISTS idx_password_resets_user ON password_resets(user_id);

CREATE INDEX IF NOT EXISTS idx_scans_monitor ON scans(monitor_id);

CREATE INDEX IF NOT EXISTS idx_scans_report_key ON scans(report_key);

CREATE INDEX IF NOT EXISTS idx_scans_tenant ON scans(tenant_id);

CREATE INDEX IF NOT EXISTS idx_sessions_token ON sessions(token_hash);

CREATE INDEX IF NOT EXISTS idx_users_email ON users(email);
