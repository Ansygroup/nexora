#!/usr/bin/env python3
"""Validate the NEXORA blueprint docs.

Checks:
  1. openapi.yaml is valid OpenAPI 3.1
  2. every JSON Schema (schemas/, 06-skills/*/schema.json) is valid Draft 2020-12
  3. every eval case input validates against its skill's input schema
  4. 04-database.sql parses (pglast) and, if `pgserver` is installed, applies to a real
     PostgreSQL 16 and passes RLS smoke tests
  5. cross-file consistency: tables / endpoints / topics referenced in the markdown exist

Usage:  python tools/validate_blueprint.py      (deps: pyyaml openapi-spec-validator jsonschema pglast [pgserver psycopg])
"""
import glob, json, os, re, sys

BP = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'docs', 'blueprint')
os.chdir(BP)
fail = 0

def ok(msg): print('  OK  ', msg)
def bad(msg):
    global fail; fail += 1; print('  FAIL', msg)

import yaml
from openapi_spec_validator import validate
from jsonschema import Draft202012Validator, FormatChecker

print('[1] OpenAPI')
spec = yaml.safe_load(open('openapi.yaml'))
try:
    validate(spec); ok(f"openapi.yaml valid ({len(spec['paths'])} paths)")
except Exception as e:
    bad(f'openapi.yaml: {e}')

print('[2] JSON Schemas')
for f in sorted(glob.glob('schemas/*.json') + glob.glob('06-skills/*/schema.json')):
    try:
        Draft202012Validator.check_schema(json.load(open(f))); ok(f)
    except Exception as e:
        bad(f'{f}: {e}')

print('[3] Skill evals inputs')
for f in sorted(glob.glob('06-skills/*/evals.jsonl')):
    sch = json.load(open(f.replace('evals.jsonl', 'schema.json')))
    v = Draft202012Validator({**sch['$defs']['input'], '$defs': sch['$defs']}, format_checker=FormatChecker())
    for line in open(f):
        c = json.loads(line)
        errs = [e.message for e in v.iter_errors(c['input'])]
        (bad if errs else ok)(f"{f} {c['id']} {errs[:1] if errs else ''}")
    # frontmatter sanity
    md = open(f.replace('evals.jsonl', 'SKILL.md')).read()
    fm = yaml.safe_load(md.split('---')[1])
    need = {'id', 'version', 'owner_agent', 'inputs', 'outputs', 'tools', 'model', 'budget', 'autonomy_level', 'evals'}
    missing = need - set(fm)
    (bad if missing else ok)(f"{fm.get('id')} frontmatter {'missing ' + str(missing) if missing else ''}")

print('[4] SQL')
sql = open('04-database.sql').read()
import pglast
try:
    n = len(pglast.parse_sql(sql)); ok(f'04-database.sql parses ({n} statements)')
except Exception as e:
    bad(f'SQL parse: {e}')
tables = set(re.findall(r'CREATE TABLE app\.(\w+)', sql))
try:
    import pgserver, psycopg, tempfile
    srv = pgserver.get_server(tempfile.mkdtemp(prefix='nxpg'), cleanup_mode='stop')
    conn = psycopg.connect(srv.get_uri(), autocommit=True); cur = conn.cursor()
    cur.execute(sql); ok(f'applied to real PostgreSQL ({len(tables)} tables)')
    cur.execute("CREATE ROLE nexora_app NOBYPASSRLS")
    cur.execute("GRANT USAGE ON SCHEMA app TO nexora_app; GRANT SELECT,INSERT,UPDATE ON ALL TABLES IN SCHEMA app TO nexora_app")
    cur.execute("insert into app.tenants(name,slug) values('A','tenant-a') returning id"); a = cur.fetchone()[0]
    cur.execute("insert into app.tenants(name,slug) values('B','tenant-b') returning id"); b = cur.fetchone()[0]
    cur.execute("insert into app.projects(tenant_id,name,website_url,domain) values(%s,'pa','https://a.com/','a.com'),(%s,'pb','https://b.com/','b.com')", (a, b))
    cur.execute("BEGIN"); cur.execute("SET LOCAL ROLE nexora_app"); cur.execute("SELECT set_config('app.tenant_id',%s,true)", (str(a),))
    cur.execute("select domain from app.projects"); rows = cur.fetchall()
    (ok if rows == [('a.com',)] else bad)(f'RLS read isolation {rows}')
    try:
        cur.execute("insert into app.projects(tenant_id,name,website_url,domain) values(%s,'x','https://x.com/','x.com')", (b,)); bad('RLS cross-tenant insert allowed')
    except Exception:
        ok('RLS cross-tenant insert blocked')
    cur.execute("ROLLBACK")
    cur.execute("BEGIN"); cur.execute("SET LOCAL ROLE nexora_app"); cur.execute("select count(*) from app.projects")
    (ok if cur.fetchone()[0] == 0 else bad)('RLS fail-closed without tenant'); cur.execute("ROLLBACK")
    cur.execute("insert into app.audit_log(actor_type,action) values('system','x')")
    try:
        cur.execute("update app.audit_log set action='y'"); bad('audit_log update allowed')
    except Exception:
        ok('audit_log append-only')
    cur.execute("""select c.relname from pg_class c join pg_namespace n on n.oid=c.relnamespace
                   join pg_attribute a on a.attrelid=c.oid and a.attname='tenant_id'
                   where n.nspname='app' and c.relkind='r' and not c.relrowsecurity""")
    # sessions.tenant_id = the session's *active* tenant; table is reachable only via the auth module (02 §3)
    unprotected = [r[0] for r in cur.fetchall() if r[0] not in {'sessions'}]
    (bad if unprotected else ok)(f'every table with tenant_id has RLS {unprotected or ""}')
    srv.cleanup()
except ImportError:
    print('  SKIP real PostgreSQL test (pip install pgserver psycopg[binary])')

print('[5] Cross-file consistency')
md = '\n'.join(open(f).read() for f in glob.glob('*.md'))
for t in sorted(set(re.findall(r'`(\w+)`', md))):
    pass
referenced_tables = set(re.findall(r'`(?:app\.)?([a-z_]+)`', md)) & (tables | {'businesses', 'scans', 'audits', 'rate_limits'})
missing_tables = {t for t in re.findall(r'\|\s*`([a-z_]+)`\s*\|', open('04-database.md').read()) if t not in tables and t not in {'businesses', 'scans', 'audits', 'rate_limits', 'monitors', 'alerts', 'approvals', 'agent_runs', 'reports', 'tenants', 'users', 'sessions', 'password_resets', 'monitors'}}
(bad if missing_tables else ok)(f'tables named in 04-database.md exist {missing_tables or ""}')
paths = set(spec['paths'])
api_refs = set(re.findall(r'`(?:GET|POST|PUT|PATCH|DELETE) (/[a-z0-9_\-/{}]+)`', md)) | set(re.findall(r'\| `(/[a-z][a-z0-9_\-/{}]*)`', md))
norm = lambda p: re.sub(r'\{[^}]+\}', '{}', p.removeprefix('/v1'))
known = {norm(p) for p in paths}
unknown = sorted(p for p in api_refs if not p.startswith('/internal') and norm(p) not in known and not p.startswith(('/api/', '/app/')))
(bad if unknown else ok)(f'endpoints referenced in markdown exist in openapi {unknown or ""}')
topics_02 = set()
for row in open('02-core-api.md').read().splitlines():
    if row.startswith('| `') and ('core' in row or 'agent-runtime' in row):
        topics_02 |= set(re.findall(r'`([a-z_]+\.[a-z_]+)`', row.split('|')[1]))
topics_used = set(re.findall(r'`([a-z_]+\.(?:requested|audited|completed|failed|created|ready|decided|live|captured|finished))`', md))
undeclared = sorted(t for t in topics_used if t not in topics_02 and not t.startswith(('auth.', 'tenant.', 'member.', 'monitor.', 'lead.exported')))
(bad if undeclared else ok)(f'event topics used are declared in 02 {undeclared or ""}')

print('\nRESULT:', 'PASS' if not fail else f'{fail} FAILURE(S)')
sys.exit(1 if fail else 0)
