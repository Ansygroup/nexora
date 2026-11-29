/**
 * NEXORA - Cloudflare Worker API.
 * Slice 1 (Business Intelligence) + Foundation auth + rate limiting.
 *
 * Auth is free-stack and self-contained: PBKDF2-SHA256 passwords (WebCrypto),
 * bearer sessions in D1 (only token hashes stored). No paid service.
 * Report access: tenant reports need a matching Bearer session; anonymous
 * reports need the per-scan key issued at creation (unguessable, in the URL).
 * Email: transactional alert + password-reset emails go through a mailer
 * adapter (Cloudflare Email sending binding on the free tier at deploy).
 * Rate limiting: fixed windows in D1 - 10 scans/h anonymous per IP,
 * 50 scans/h per tenant, 10 auth attempts/15min per IP.
 * Supervised autonomy: Level-2 actions are only recorded as pending approvals;
 * Level-3 actions are refused outright. Nothing sensitive executes here.
 */

import { validateUrl, isPublicIpv4, auditHtml, scoreAudit, topIssues, compareWithCompetitors, GRADE_LABELS, SITE_PROFILES } from '../../packages/site-audit/index.js';
import { buildReportHtml, buildReportPdf } from '../../packages/report/index.js';
import { ASSETS } from './assets.gen.js';
import { PAGE_INDEX, PAGE_DASHBOARD } from './pages.gen.js';

const MAX_COMPETITORS = 3;
const MAX_MONITORS_PER_TENANT = 10;
const FETCH_TIMEOUT_MS = 12000;
const MAX_BYTES = 500_000;
const UA = 'NexoraAudit/0.1 (+one-time site audit requested by the site owner)';
const SESSION_DAYS = 30;

const LIMITS = {
  scanAnonPerHour: 10,
  scanTenantPerHour: 50,
  authPer15Min: 10,
  monitorOpsPerHour: 20,
};

const APPROVAL_REQUIRED = ['publish_site', 'send_campaign', 'publish_content', 'change_brand', 'launch_ads', 'edit_production'];
const RESTRICTED = ['spend_money', 'refund_payment', 'delete_customer_data', 'transfer_domain', 'change_security_settings'];

function json(data, status = 200) {
  return new Response(JSON.stringify(data, null, 2), {
    status,
    headers: { 'content-type': 'application/json; charset=utf-8' },
  });
}
const err = (status, message, extra = {}) => json({ error: message, ...extra }, status);
const uid = (p) => `${p}_${crypto.randomUUID().replace(/-/g, '').slice(0, 20)}`;

async function readJson(request) {
  try { return await request.json(); } catch { return null; }
}

const bytesToHex = (b) => [...b].map((x) => x.toString(16).padStart(2, '0')).join('');
const hexToBytes = (h) => new Uint8Array(h.match(/../g).map((x) => parseInt(x, 16)));

async function sha256Hex(s) {
  const d = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(s));
  return bytesToHex(new Uint8Array(d));
}

export async function hashPassword(password, saltHex = null) {
  const salt = saltHex ? hexToBytes(saltHex) : crypto.getRandomValues(new Uint8Array(16));
  const key = await crypto.subtle.importKey('raw', new TextEncoder().encode(password), 'PBKDF2', false, ['deriveBits']);
  const bits = await crypto.subtle.deriveBits({ name: 'PBKDF2', salt, iterations: 100_000, hash: 'SHA-256' }, key, 256);
  return { hash: bytesToHex(new Uint8Array(bits)), salt: bytesToHex(salt) };
}

/** Fixed-window rate limiter on D1. Returns true when the call is allowed. */
export async function rateLimit(db, key, limit, windowSeconds) {
  const w = Math.floor(Date.now() / 1000 / windowSeconds) * windowSeconds;
  const row = await db.prepare(
    'INSERT INTO rate_limits (key, window_start, count) VALUES (?,?,1) ON CONFLICT(key, window_start) DO UPDATE SET count = count + 1 RETURNING count',
  ).bind(key, w).first();
  return (row?.count ?? limit + 1) <= limit;
}

function clientIp(request) {
  return request.headers.get('cf-connecting-ip') || 'local';
}

/**
 * Mailer adapter for the Cloudflare Email sending binding (free tier).
 * The binding is configured at deploy (wrangler.toml [[send_email]], verified
 * sending domain); until then the app runs with mailer = null and email
 * features report themselves as not configured. Tests inject a fake mailer.
 */
export function mailerFrom(env) {
  if (!env || !env.EMAIL || typeof env.EMAIL.send !== 'function') return null;
  const from = env.EMAIL_FROM || 'alerts@nexora.example.com';
  return {
    async send({ to, subject, text }) {
      const raw = [
        `From: ${from}`, `To: ${to}`, `Subject: ${subject}`,
        'MIME-Version: 1.0', 'Content-Type: text/plain; charset=utf-8',
        '', text,
      ].join('\r\n');
      await env.EMAIL.send({ from, to, raw });
    },
  };
}

/** Fail closed for DNS failures, private answers, or IPv6-only destinations. */
export async function resolvePublicHost(host, dnsFetch=globalThis.fetch) {
  if(/^\d+\.\d+\.\d+\.\d+$/.test(host))return isPublicIpv4(host);
  const answers=[];
  for(const type of ['A','AAAA']) {
    const r=await dnsFetch('https://cloudflare-dns.com/dns-query?name='+encodeURIComponent(host)+'&type='+type,{headers:{accept:'application/dns-json'},signal:AbortSignal.timeout(4000),redirect:'manual'});
    if(!r.ok)throw new Error('DNS HTTP '+r.status);
    const d=await r.json();if(d.Status!==0)throw new Error('DNS lookup failed');
    answers.push(...(d.Answer||[]).filter(a=>a.type===1||a.type===28));
  }
  if(!answers.some(a=>a.type===1))return false;
  return answers.every(a=>a.type===1?isPublicIpv4(a.data):/^[23][0-9a-f]{3}:/i.test(a.data)&&!/^2001:(?:[01]?[0-9a-f]{1,2}:|db8:)|^2002:|^3fff:/i.test(a.data));
}

/** Fetch one URL with guards; returns {ok, html?, metrics, reason?}. Never throws. */
export async function fetchPage(urlStr, fetchImpl = globalThis.fetch, resolver = fetchImpl === globalThis.fetch ? resolvePublicHost : null) {
  const v = validateUrl(urlStr);
  if (!v.ok) return { ok: false, reason: v.reason };
  try { if(resolver && !await resolver(v.hostname))return {ok:false,reason:'DNS target is not publicly routable',url:v.url}; }
  catch(e) {return {ok:false,reason:'DNS target could not be verified: '+String(e.message).slice(0,120),url:v.url};}
  const t0 = Date.now();
  let res;
  try {
    res = await fetchImpl(v.url, {
      redirect: 'manual',
      signal: AbortSignal.timeout(FETCH_TIMEOUT_MS),
      headers: { 'user-agent': UA, accept: 'text/html' },
    });
  } catch (e) {
    return { ok: false, reason: `fetch failed: ${e.message}`, url: v.url };
  }
  const ttfbSeconds = (Date.now() - t0) / 1000;
  if (res.status >= 300 && res.status < 400) {
    const location = res.headers?.get('location');
    if (!location) return { ok: false, reason: 'redirect without location', url: v.url };
    const target = validateUrl(new URL(location, v.url).href);
    if (!target.ok) return { ok: false, reason: 'unsafe redirect: ' + target.reason, url: v.url };
    return { ok: false, reason: 'redirect detected; scan the final URL directly: ' + target.url, url: v.url };
  }
  let html='';let bytes=0;
  try {
    const size=Number(res.headers?.get('content-length'));
    if(size>MAX_BYTES){await res.body?.cancel();return {ok:false,reason:'response exceeds size limit',url:v.url};}
    if(!res.body?.getReader)throw new Error('streaming response required');
    const reader=res.body.getReader(),decoder=new TextDecoder();
    const deadline=Date.now()+FETCH_TIMEOUT_MS;
    try {
      while(true){
        let timer;const timeout=new Promise((_,reject)=>{timer=setTimeout(()=>reject(new Error('body timeout')),Math.max(1,deadline-Date.now()));});
        let item;try{item=await Promise.race([reader.read(),timeout]);}finally{clearTimeout(timer);}
        if(item.done)break;bytes+=item.value.byteLength;
        if(bytes>MAX_BYTES)throw new Error('response exceeds size limit');
        html+=decoder.decode(item.value,{stream:true});
      }
      html+=decoder.decode();
    }catch(e){await reader.cancel().catch(()=>{});throw e;}
    finally{reader.releaseLock();}
  }catch(e){return {ok:false,reason:'body read failed: '+e.message,url:v.url};}
  return {
    ok: res.ok,
    url: res.url || v.url,
    hostname: v.hostname,
    reason: res.ok ? null : `HTTP ${res.status}`,
    html,
    metrics: {
      httpStatus: res.status,
      ttfbSeconds,
      loadSeconds: (Date.now() - t0) / 1000,
      homepageBytes: new TextEncoder().encode(html).length,
    },
  };
}

export function analyzePage(page, extraMetrics = {}, profile) {
  const findings = auditHtml(page.html, { url: page.url,profile });
  const metrics = { ...page.metrics, ...extraMetrics };
  const score = scoreAudit(findings, metrics);
  const issues = topIssues(findings, metrics);
  return { findings, metrics, score, issues };
}

export async function sampleEditorial(page, doFetch) {
  const f=auditHtml(page.html,{url:page.url});
  if(f.profile!=='editorial')return [];
  const out=[];
  for(const url of f.articleLinks){const p=await fetchPage(url,doFetch);if(!p.ok){out.push({url,status:'failed',reason:p.reason});continue;}const a=auditHtml(p.html,{url:p.url});out.push({url,status:'ok',title:a.title,h1Count:a.h1Count,wordCount:a.wordCount,canonical:a.canonical,schemaTypes:a.schemaTypes,images:a.images,imagesMissingAlt:a.imagesMissingAlt});}
  return out;
}
export function buildScanResult({ url, industry, mainPage, competitorPages, articleSamples=[], profile }) {
  const main = analyzePage(mainPage,{},profile);
  const competitors = competitorPages.filter((p) => p.ok).map((p) => {
    const a = analyzePage(p);
    return { domain: p.hostname, url: p.url, ...a };
  });
  const failedCompetitors = competitorPages.filter((p) => !p.ok).map((p) => ({ url: p.url || null, reason: p.reason }));
  const comparison = competitors.length
    ? compareWithCompetitors(main.findings, competitors.map((c) => c.findings))
    : null;
  return {
    business: {
      name: main.findings.title || new URL(url).hostname,
      url,
      industry: main.findings.profile,
      profile:main.findings.profile,
      detection:main.findings.profileDetection,
    },
    main: { domain: new URL(url).hostname, url, ...main, articleSamples },
    competitors,
    failedCompetitors,
    comparison,
    methodNote: 'Deterministic measurements from fetched pages only; no AI-generated claims. Industry detection is a keyword heuristic.',
  };
}

/** Pure weekly change detection between two stored `main` results. */
export function diffScans(prevMain, currMain) {
  const prevIssues = new Set(prevMain?.issues || []);
  const currIssues = new Set(currMain?.issues || []);
  const newIssues = [...currIssues].filter((i) => !prevIssues.has(i));
  const resolvedIssues = [...prevIssues].filter((i) => !currIssues.has(i));
  const prevScore = prevMain?.score?.healthScore100 ?? 0;
  const currScore = currMain?.score?.healthScore100 ?? 0;
  return {
    changed: newIssues.length > 0 || resolvedIssues.length > 0 || prevScore !== currScore,
    prevScore,
    currScore,
    scoreDelta: currScore - prevScore,
    gradeFrom: prevMain?.score?.grade ?? null,
    gradeTo: currMain?.score?.grade ?? null,
    gradeChange: (prevMain?.score?.grade ?? null) !== (currMain?.score?.grade ?? null),
    newIssues,
    resolvedIssues,
  };
}

function diffMessage(diff, url) {
  const parts = [
    `Weekly check: site health ${diff.prevScore} -> ${diff.currScore} (${diff.scoreDelta >= 0 ? '+' : ''}${diff.scoreDelta})`,
  ];
  if (diff.gradeChange) parts.push(`grade ${diff.gradeFrom} -> ${diff.gradeTo}`);
  if (diff.resolvedIssues.length) parts.push(`resolved ${diff.resolvedIssues.length} finding(s)`);
  if (diff.newIssues.length) {
    parts.push(`${diff.newIssues.length} new finding(s): ${diff.newIssues.slice(0, 3).join(' | ')}`);
  }
  return `${parts.join('. ')}. [${url}]`;
}

async function insertAlert(db, { tenantId, monitorId, scanId, kind, message }) {
  await db.prepare('INSERT INTO alerts (id, tenant_id, monitor_id, scan_id, kind, message) VALUES (?,?,?,?,?,?)')
    .bind(uid('alert'), tenantId, monitorId, scanId, kind, message).run();
}

/**
 * Weekly monitoring: re-scan every active monitor, store the scan as usual,
 * and write an in-app alert when measured results changed (or the site went
 * unreachable). System actor: no rate limits, agent run recorded as
 * 'weekly-monitor'. In-app alerts only - no email sending yet.
 */
export async function runMonitoring({ db, fetchImpl, mailer } = {}) {
  const doFetch = fetchImpl || globalThis.fetch;
  const { results: monitors } = await db.prepare('SELECT * FROM monitors WHERE active = 1').all();
  const summary = { monitors: monitors.length, scanned: 0, failed: 0, alerts: 0, emailsSent: 0 };

  async function notify(m, scanId, kind, message) {
    await insertAlert(db, { tenantId: m.tenant_id, monitorId: m.id, scanId, kind, message });
    summary.alerts += 1;
    if (!mailer) return;
    const owner = await db.prepare("SELECT email, email_alerts FROM users WHERE tenant_id = ? AND role = 'owner'")
      .bind(m.tenant_id).first();
    if (!owner || !owner.email_alerts) return;
    try {
      await mailer.send({
        to: owner.email,
        subject: `NEXORA weekly alert: ${kind === 'fetch_failed' ? 'site unreachable' : 'site changed'} (${m.url})`,
        text: `${message}\n\nSign in to your NEXORA dashboard for the full report. You are receiving this because weekly monitoring is on for this site.`,
      });
      summary.emailsSent += 1;
    } catch { /* the in-app alert stands; email failures are not retried */ }
  }
  for (const m of monitors) {
    const competitorUrls = JSON.parse(m.competitor_urls || '[]').slice(0, MAX_COMPETITORS);
    const mainPage = await fetchPage(m.url, doFetch);
    const scanId = uid('scan');
    if (!mainPage.ok) {
      await db.prepare('INSERT INTO scans (id, tenant_id, url, industry, status, error, monitor_id, report_key) VALUES (?,?,?,?,?,?,?,?)')
        .bind(scanId, m.tenant_id, m.url, null, 'failed', mainPage.reason, m.id, null).run();
      summary.failed += 1;
      const prev = await db.prepare('SELECT status FROM scans WHERE monitor_id = ? AND id != ? ORDER BY created_at DESC LIMIT 1')
        .bind(m.id, scanId).first();
      if (!prev || prev.status !== 'failed') {
        await notify(m, scanId, 'fetch_failed', `Weekly check could not fetch ${m.url}: ${mainPage.reason}`);
      }
      continue;
    }
    const competitorPages = [];
    for (const c of competitorUrls) competitorPages.push(await fetchPage(c, doFetch));
    const result = buildScanResult({ url: m.url, industry: null, mainPage, competitorPages, articleSamples:await sampleEditorial(mainPage,doFetch) });

    await db.prepare('INSERT INTO scans (id, tenant_id, url, industry, status, error, monitor_id, report_key) VALUES (?,?,?,?,?,?,?,?)')
      .bind(scanId, m.tenant_id, m.url, result.business.industry, 'done', null, m.id, null).run();
    await db.prepare('INSERT INTO agent_runs (id, tenant_id, agent, skill, status, input_json, output_json) VALUES (?,?,?,?,?,?,?)')
      .bind(uid('run'), m.tenant_id, 'weekly-monitor', 'business-intelligence@1.0.0', 'done',
        JSON.stringify({ url: m.url, competitorUrls, monitorId: m.id }),
        JSON.stringify({ healthScore: result.main.score.healthScore100, grade: result.main.score.grade, issues: result.main.issues.length })).run();
    const auditRows = [{ role: 'main', ...result.main }, ...result.competitors.map((c) => ({ role: 'competitor', ...c }))];
    for (const a of auditRows) {
      await db.prepare('INSERT INTO audits (id, scan_id, role, url, domain, http_status, metrics_json, findings_json, health_score, gap_score, grade, issues_json) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)')
        .bind(uid('audit'), scanId, a.role, a.url, a.domain, a.metrics.httpStatus ?? null,
          JSON.stringify(a.metrics), JSON.stringify(a.findings),
          a.score.healthScore100, a.score.gapScore100, a.score.grade, JSON.stringify(a.issues)).run();
    }
    const html = buildReportHtml({
      business: result.business, main: result.main,
      competitors: result.competitors, comparison: result.comparison,
    });
    await db.prepare('INSERT INTO reports (id, scan_id, report_json, html) VALUES (?,?,?,?)')
      .bind(uid('report'), scanId, JSON.stringify(result), html).run();
    summary.scanned += 1;

    const prevRow = await db.prepare(
      "SELECT r.report_json AS report_json FROM scans s JOIN reports r ON r.scan_id = s.id WHERE s.monitor_id = ? AND s.status = 'done' AND s.id != ? ORDER BY s.created_at DESC LIMIT 1",
    ).bind(m.id, scanId).first();
    if (!prevRow) continue; // first successful scan is the baseline; no alert
    const diff = diffScans(JSON.parse(prevRow.report_json).main, result.main);
    if (diff.changed) {
      await notify(m, scanId, 'change', diffMessage(diff, m.url));
    }
  }
  return summary;
}

export function createApp({ db, fetchImpl, mailer } = {}) {
  const doFetch = fetchImpl || globalThis.fetch;

  async function createSession(user) {
    const token = bytesToHex(crypto.getRandomValues(new Uint8Array(32)));
    const id = uid('sess');
    const expires = new Date(Date.now() + SESSION_DAYS * 86400_000).toISOString();
    await db.prepare('INSERT INTO sessions (id, user_id, tenant_id, token_hash, expires_at) VALUES (?,?,?,?,?)')
      .bind(id, user.id, user.tenant_id, await sha256Hex(token), expires).run();
    return { token, expiresAt: expires };
  }

  /** Resolve a session from the Authorization header, or null. */
  async function sessionFrom(request) {
    const h = request.headers.get('authorization') || '';
    const m = h.match(/^Bearer\s+(.+)$/i);
    if (!m) return null;
    const tokenHash = await sha256Hex(m[1].trim());
    const row = await db.prepare(
      'SELECT s.id AS session_id, s.expires_at, u.id AS user_id, u.tenant_id, u.email, u.name, u.role FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token_hash = ?',
    ).bind(tokenHash).first();
    if (!row) return null;
    if (new Date(row.expires_at).getTime() < Date.now()) return null;
    return row;
  }

  /**
   * Report access rule: a tenant's report needs a Bearer session of that same
   * tenant (cross-tenant reads answer 404, not 403); an anonymous report needs
   * the per-scan key issued at creation. No more bare view-by-link.
   */
  async function guardReportAccess(request, scanRow) {
    if (scanRow.scan_tenant) {
      const s = await sessionFrom(request);
      if (!s) return err(401, 'authentication required');
      if (s.tenant_id !== scanRow.scan_tenant) return err(404, 'report not found');
      return null;
    }
    const k = new URL(request.url).searchParams.get('k');
    if (!k) return err(401, 'report key required (the link issued when the scan was created)');
    if (!scanRow.report_key || k !== scanRow.report_key) return err(403, 'invalid report key');
    return null;
  }

  const REPORT_JOIN = 'SELECT s.tenant_id AS scan_tenant, s.report_key AS report_key, r.* FROM reports r JOIN scans s ON s.id = r.scan_id WHERE r.scan_id = ?';

  async function handle(request) {
    const url = new URL(request.url);
    const path = url.pathname.replace(/\/+$/, '') || '/';
    const method = request.method;
    const ip = clientIp(request);

    if (method === 'GET' && path === '/health') {
      return json({ ok: true, service: 'nexora', slice: 'business-intelligence+auth', time: new Date().toISOString() });
    }

    // ---- static pages (served by the Worker; no separate Pages deploy) ----
    const htmlPage = (markup) => new Response(markup, { headers: { 'content-type': 'text/html; charset=utf-8' } });
    if (method === 'GET' && path === '/') return htmlPage(PAGE_INDEX);
    if (method === 'GET' && (path === '/dashboard' || path === '/dashboard.html')) return htmlPage(PAGE_DASHBOARD);

    if(method==='GET'&&path.startsWith('/assets/')){
      const asset=ASSETS[path.slice(8)];if(!asset)return err(404,'asset not found');
      return new Response(Uint8Array.from(atob(asset.base64),c=>c.charCodeAt(0)),{headers:{'content-type':asset.type,'cache-control':'public, max-age=3600'}});
    }

    // ---- auth ----
    if (method === 'POST' && path === '/api/auth/signup') {
      if (!(await rateLimit(db, `auth:${ip}`, LIMITS.authPer15Min, 900))) return err(429, 'too many attempts; try later');
      const body = await readJson(request);
      if (!body) return err(400, 'invalid JSON body');
      const email = String(body.email || '').trim().toLowerCase();
      if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) return err(400, 'valid email is required');
      if (typeof body.password !== 'string' || body.password.length < 8) return err(400, 'password must be at least 8 characters');
      if (!body.tenantName || typeof body.tenantName !== 'string') return err(400, 'tenantName (your business or agency name) is required');
      const existing = await db.prepare('SELECT id FROM users WHERE email = ?').bind(email).first();
      if (existing) return err(409, 'an account with this email already exists');
      const tenantId = uid('tenant');
      await db.prepare('INSERT INTO tenants (id, name, kind) VALUES (?,?,?)')
        .bind(tenantId, body.tenantName.trim().slice(0, 120), body.kind === 'agency' ? 'agency' : 'business').run();
      const { hash, salt } = await hashPassword(body.password);
      const userId = uid('user');
      await db.prepare('INSERT INTO users (id, tenant_id, email, name, role, password_hash, password_salt) VALUES (?,?,?,?,?,?,?)')
        .bind(userId, tenantId, email, (body.name || '').slice(0, 120) || null, 'owner', hash, salt).run();
      const session = await createSession({ id: userId, tenant_id: tenantId });
      return json({ userId, tenantId, email, ...session }, 201);
    }

    if (method === 'POST' && path === '/api/auth/login') {
      if (!(await rateLimit(db, `auth:${ip}`, LIMITS.authPer15Min, 900))) return err(429, 'too many attempts; try later');
      const body = await readJson(request);
      if (!body) return err(400, 'invalid JSON body');
      const email = String(body.email || '').trim().toLowerCase();
      const user = await db.prepare('SELECT * FROM users WHERE email = ?').bind(email).first();
      if (!user || !user.password_hash) return err(401, 'invalid email or password');
      const { hash } = await hashPassword(String(body.password || ''), user.password_salt);
      if (hash !== user.password_hash) return err(401, 'invalid email or password');
      const session = await createSession(user);
      return json({ userId: user.id, tenantId: user.tenant_id, email: user.email, ...session });
    }

    if (method === 'GET' && path === '/api/auth/me') {
      const s = await sessionFrom(request);
      if (!s) return err(401, 'authentication required');
      return json({ userId: s.user_id, tenantId: s.tenant_id, email: s.email, name: s.name, role: s.role, expiresAt: s.expires_at });
    }

    if (method === 'POST' && path === '/api/auth/reset-request') {
      if (!(await rateLimit(db, `auth:${ip}`, LIMITS.authPer15Min, 900))) return err(429, 'too many attempts; try later');
      const body = await readJson(request);
      const email = String(body?.email || '').trim().toLowerCase();
      if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) return err(400, 'valid email is required');
      if (!mailer) return err(503, 'email sending is not configured yet');
      const user = await db.prepare('SELECT * FROM users WHERE email = ?').bind(email).first();
      if (user) {
        const token = bytesToHex(crypto.getRandomValues(new Uint8Array(32)));
        const expires = new Date(Date.now() + 3600_000).toISOString();
        await db.prepare('INSERT INTO password_resets (id, user_id, token_hash, expires_at) VALUES (?,?,?,?)')
          .bind(uid('reset'), user.id, await sha256Hex(token), expires).run();
        await mailer.send({
          to: email,
          subject: 'NEXORA password reset',
          text: `A password reset was requested for this account.\n\nReset token (valid 1 hour, single use):\n${token}\n\nIf this was not you, ignore this email; your password is unchanged.`,
        });
      }
      // Same answer whether or not the account exists (no enumeration).
      return json({ ok: true, note: 'if this email has an account, a reset token was sent' });
    }

    if (method === 'POST' && path === '/api/auth/reset') {
      if (!(await rateLimit(db, `auth:${ip}`, LIMITS.authPer15Min, 900))) return err(429, 'too many attempts; try later');
      const body = await readJson(request);
      if (!body || typeof body.token !== 'string' || typeof body.password !== 'string' || body.password.length < 8) {
        return err(400, 'token and a new password (8+ chars) are required');
      }
      const row = await db.prepare('SELECT * FROM password_resets WHERE token_hash = ?')
        .bind(await sha256Hex(body.token.trim())).first();
      if (!row || row.used_at || new Date(row.expires_at).getTime() < Date.now()) {
        return err(400, 'invalid or expired reset token');
      }
      const { hash, salt } = await hashPassword(body.password);
      const claim=crypto.randomUUID(), now=new Date().toISOString();
      const statements=[
        db.prepare('UPDATE password_resets SET used_at = ?, claim_id = ? WHERE id = ? AND used_at IS NULL AND expires_at > ?').bind(now,claim,row.id,now),
        db.prepare('UPDATE users SET password_hash = ?, password_salt = ? WHERE id = (SELECT user_id FROM password_resets WHERE id = ? AND claim_id = ?)').bind(hash,salt,row.id,claim),
        db.prepare('DELETE FROM sessions WHERE user_id = (SELECT user_id FROM password_resets WHERE id = ? AND claim_id = ?)').bind(row.id,claim),
      ];
      const results=await db.batch(statements);
      if(!results[0].meta?.changes)return err(400,'invalid or expired reset token');
      return json({ ok: true, note: 'password updated; all previous sessions signed out' });
    }

    if (method === 'POST' && path === '/api/auth/logout') {
      const h = request.headers.get('authorization') || '';
      const m = h.match(/^Bearer\s+(.+)$/i);
      if (m) {
        await db.prepare('DELETE FROM sessions WHERE token_hash = ?').bind(await sha256Hex(m[1].trim())).run();
      }
      return json({ ok: true });
    }

    // ---- scans (Business Intelligence) ----
    if (method === 'POST' && path === '/api/scans') {
      const session = await sessionFrom(request);
      const allowed = session
        ? await rateLimit(db, `scan:tenant:${session.tenant_id}`, LIMITS.scanTenantPerHour, 3600)
        : await rateLimit(db, `scan:anon:${ip}`, LIMITS.scanAnonPerHour, 3600);
      if (!allowed) return err(429, 'rate limit reached; try later', { limit: session ? `${LIMITS.scanTenantPerHour}/hour` : `${LIMITS.scanAnonPerHour}/hour (sign in for more)` });

      const body = await readJson(request);
      if (!body) return err(400, 'invalid JSON body');
      if(body.profile && !SITE_PROFILES.includes(body.profile))return err(400,'unknown site profile');
      const v = validateUrl(body.url || '');
      if (!v.ok) return err(400, `url: ${v.reason}`);
      const competitorUrls = Array.isArray(body.competitorUrls) ? body.competitorUrls.slice(0, MAX_COMPETITORS) : [];
      for (const c of competitorUrls) {
        const cv = validateUrl(String(c || ''));
        if (!cv.ok) return err(400, `competitor url: ${cv.reason}`);
      }
      const tenantId = session ? session.tenant_id : null;
      const reportKey = session ? null : bytesToHex(crypto.getRandomValues(new Uint8Array(24)));

      const mainPage = await fetchPage(v.url, doFetch);
      const scanId = uid('scan');
      if (!mainPage.ok) {
        await db.prepare('INSERT INTO scans (id, tenant_id, url, industry, status, error, monitor_id, report_key) VALUES (?,?,?,?,?,?,?,?)')
          .bind(scanId, tenantId, v.url, body.industry || null, 'failed', mainPage.reason, null, reportKey).run();
        return err(422, `could not fetch the site: ${mainPage.reason}`, { scanId });
      }
      const competitorPages = [];
      for (const c of competitorUrls) competitorPages.push(await fetchPage(c, doFetch));

      const result = buildScanResult({ url: v.url, industry: body.industry || null, mainPage, competitorPages, articleSamples:await sampleEditorial(mainPage,doFetch),profile:body.profile });

      await db.prepare('INSERT INTO scans (id, tenant_id, url, industry, status, error, monitor_id, report_key) VALUES (?,?,?,?,?,?,?,?)')
        .bind(scanId, tenantId, v.url, result.business.industry, 'done', null, null, reportKey).run();
      const runId = uid('run');
      await db.prepare('INSERT INTO agent_runs (id, tenant_id, agent, skill, status, input_json, output_json) VALUES (?,?,?,?,?,?,?)')
        .bind(runId, tenantId, 'business-analyst', 'business-intelligence@1.0.0', 'done',
          JSON.stringify({ url: v.url, competitorUrls }),
          JSON.stringify({ healthScore: result.main.score.healthScore100, grade: result.main.score.grade, issues: result.main.issues.length })).run();
      const auditRows = [{ role: 'main', ...result.main }, ...result.competitors.map((c) => ({ role: 'competitor', ...c }))];
      for (const a of auditRows) {
        await db.prepare('INSERT INTO audits (id, scan_id, role, url, domain, http_status, metrics_json, findings_json, health_score, gap_score, grade, issues_json) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)')
          .bind(uid('audit'), scanId, a.role, a.url, a.domain, a.metrics.httpStatus ?? null,
            JSON.stringify(a.metrics), JSON.stringify(a.findings),
            a.score.healthScore100, a.score.gapScore100, a.score.grade, JSON.stringify(a.issues)).run();
      }
      const html = buildReportHtml({
        business: result.business,
        main: result.main,
        competitors: result.competitors,
        comparison: result.comparison,
      });
      const reportId = uid('report');
      await db.prepare('INSERT INTO reports (id, scan_id, report_json, html) VALUES (?,?,?,?)')
        .bind(reportId, scanId, JSON.stringify(result), html).run();

      const kq = reportKey ? `?k=${reportKey}` : '';
      return json({
        scanId,
        reportId,
        business: result.business,
        profile:result.main.findings.profile,
        coverageNote:result.main.score.coverageNote||null,
        healthScore: result.main.score.healthScore100,
        grade: result.main.score.grade,
        gradeLabel: GRADE_LABELS[result.main.score.grade],
        issues: result.main.issues,
        competitors: result.competitors.map((c) => ({ domain: c.domain, healthScore: c.score.healthScore100, grade: c.score.grade, issues: c.issues.length })),
        failedCompetitors: result.failedCompetitors,
        comparison: result.comparison,
        methodNote: result.methodNote,
        reportUrl: `/api/scans/${scanId}${kq}`,
        reportHtmlUrl: `/api/scans/${scanId}/report.html${kq}`,
        reportPdfUrl: `/api/scans/${scanId}/report.pdf${kq}`,
        ...(reportKey ? { reportKey } : {}),
        tenantId,
      }, 201);
    }

    // Scan history: auth required; a tenant only ever sees its own scans.
    if (method === 'GET' && path === '/api/scans') {
      const session = await sessionFrom(request);
      if (!session) return err(401, 'authentication required');
      const { results } = await db.prepare(
        'SELECT id, url, industry, status, created_at FROM scans WHERE tenant_id = ? ORDER BY created_at DESC LIMIT 200',
      ).bind(session.tenant_id).all();
      return json({ count: results.length, scans: results });
    }

    const scanMatch = path.match(/^\/api\/scans\/([^/]+)(?:\/report)?$/);
    if (method === 'GET' && scanMatch) {
      const row = await db.prepare(REPORT_JOIN).bind(scanMatch[1]).first();
      if (!row) return err(404, 'report not found');
      const denied = await guardReportAccess(request, row);
      if (denied) return denied;
      return json({ id: row.id, scanId: row.scan_id, report: JSON.parse(row.report_json || '{}'), createdAt: row.created_at });
    }

    const htmlMatch = path.match(/^\/api\/scans\/([^/]+)\/report\.html$/);
    if (method === 'GET' && htmlMatch) {
      const row = await db.prepare(REPORT_JOIN).bind(htmlMatch[1]).first();
      if (!row) return err(404, 'report not found');
      const denied = await guardReportAccess(request, row);
      if (denied) return denied;
      return new Response(buildReportHtml({...JSON.parse(row.report_json),lang:url.searchParams.get('lang')==='ar'?'ar':'en',baseUrl:url.origin+'/'}), { headers: { 'content-type': 'text/html; charset=utf-8' } });
    }

    // ---- supervised autonomy ----
    if (method === 'POST' && path === '/api/actions') {
      const body = await readJson(request);
      if (!body || typeof body.action !== 'string') return err(400, 'action is required');
      if (RESTRICTED.includes(body.action)) {
        return err(403, `action '${body.action}' is restricted and cannot be requested`, { level: 3 });
      }
      if (!APPROVAL_REQUIRED.includes(body.action)) {
        return err(400, `unknown action; known approval-required actions: ${APPROVAL_REQUIRED.join(', ')}`);
      }
      const id = uid('approval');
      await db.prepare('INSERT INTO approvals (id, tenant_id, agent_run_id, action, reason, impact) VALUES (?,?,?,?,?,?)')
        .bind(id, body.tenantId || null, body.agentRunId || null, body.action, body.reason || null, body.impact || null).run();
      return json({ id, status: 'pending', note: 'recorded for human approval; nothing was executed' }, 201);
    }

    const approveMatch = path.match(/^\/api\/approvals\/([^/]+)\/decide$/);
    if (method === 'PATCH' && approveMatch) {
      return err(403, 'approval decisions are disabled until verified human authorization is configured');
    }

    const pdfMatch = path.match(/^\/api\/scans\/([^/]+)\/report\.pdf$/);
    if (method === 'GET' && pdfMatch) {
      const row = await db.prepare(REPORT_JOIN).bind(pdfMatch[1]).first();
      if (!row) return err(404, 'report not found');
      const denied = await guardReportAccess(request, row);
      if (denied) return denied;
      const bytes = buildReportPdf(JSON.parse(row.report_json),url.searchParams.get('lang')==='ar'?'ar':'en');
      return new Response(bytes, {
        headers: {
          'content-type': 'application/pdf',
          'content-disposition': 'attachment; filename="nexora-report.pdf"',
        },
      });
    }

    // ---- weekly monitoring (in-app alerts only) ----
    if (method === 'POST' && path === '/api/monitors') {
      const session = await sessionFrom(request);
      if (!session) return err(401, 'authentication required');
      if (!(await rateLimit(db, `monitor:tenant:${session.tenant_id}`, LIMITS.monitorOpsPerHour, 3600))) {
        return err(429, 'too many monitor changes; try later');
      }
      const body = await readJson(request);
      if (!body) return err(400, 'invalid JSON body');
      const v = validateUrl(body.url || '');
      if (!v.ok) return err(400, `url: ${v.reason}`);
      const competitorUrls = Array.isArray(body.competitorUrls) ? body.competitorUrls.slice(0, MAX_COMPETITORS) : [];
      for (const c of competitorUrls) {
        const cv = validateUrl(String(c || ''));
        if (!cv.ok) return err(400, `competitor url: ${cv.reason}`);
      }
      const existing = await db.prepare('SELECT * FROM monitors WHERE tenant_id = ? AND url = ?')
        .bind(session.tenant_id, v.url).first();
      if (existing) {
        await db.prepare('UPDATE monitors SET active = 1, competitor_urls = ? WHERE id = ?')
          .bind(JSON.stringify(competitorUrls), existing.id).run();
        return json({ id: existing.id, url: v.url, competitorUrls, active: true, note: 'weekly monitoring updated' });
      }
      const countRow = await db.prepare('SELECT COUNT(*) AS n FROM monitors WHERE tenant_id = ? AND active = 1')
        .bind(session.tenant_id).first();
      if ((countRow?.n ?? 0) >= MAX_MONITORS_PER_TENANT) {
        return err(429, `monitor limit reached (${MAX_MONITORS_PER_TENANT} active sites per account)`);
      }
      const id = uid('mon');
      await db.prepare('INSERT INTO monitors (id, tenant_id, url, competitor_urls, active) VALUES (?,?,?,?,1)')
        .bind(id, session.tenant_id, v.url, JSON.stringify(competitorUrls)).run();
      return json({ id, url: v.url, competitorUrls, active: true, note: 'weekly monitoring on; changes appear as in-app alerts' }, 201);
    }

    if (method === 'GET' && path === '/api/monitors') {
      const session = await sessionFrom(request);
      if (!session) return err(401, 'authentication required');
      const { results } = await db.prepare('SELECT * FROM monitors WHERE tenant_id = ? ORDER BY created_at DESC')
        .bind(session.tenant_id).all();
      return json({
        count: results.length,
        monitors: results.map((m) => ({
          id: m.id, url: m.url, competitorUrls: JSON.parse(m.competitor_urls || '[]'),
          active: !!m.active, createdAt: m.created_at,
        })),
      });
    }

    const monMatch = path.match(/^\/api\/monitors\/([^/]+)$/);
    if (method === 'DELETE' && monMatch) {
      const session = await sessionFrom(request);
      if (!session) return err(401, 'authentication required');
      const res = await db.prepare('UPDATE monitors SET active = 0 WHERE id = ? AND tenant_id = ?')
        .bind(monMatch[1], session.tenant_id).run();
      if (!res.meta?.changes) return err(404, 'monitor not found');
      return json({ id: monMatch[1], active: false });
    }

    if (method === 'GET' && path === '/api/alerts') {
      const session = await sessionFrom(request);
      if (!session) return err(401, 'authentication required');
      const { results } = await db.prepare(
        'SELECT a.id, a.kind, a.message, a.read_at, a.created_at, m.url FROM alerts a LEFT JOIN monitors m ON m.id = a.monitor_id WHERE a.tenant_id = ? ORDER BY a.created_at DESC LIMIT 100',
      ).bind(session.tenant_id).all();
      return json({ count: results.length, unread: results.filter((a) => !a.read_at).length, alerts: results });
    }

    const alertMatch = path.match(/^\/api\/alerts\/([^/]+)\/read$/);
    if (method === 'PATCH' && alertMatch) {
      const session = await sessionFrom(request);
      if (!session) return err(401, 'authentication required');
      const res = await db.prepare("UPDATE alerts SET read_at = datetime('now') WHERE id = ? AND tenant_id = ?")
        .bind(alertMatch[1], session.tenant_id).run();
      if (!res.meta?.changes) return err(404, 'alert not found');
      return json({ id: alertMatch[1], read: true });
    }

    return err(404, 'not found', { path, method });
  }

  return {
    fetch: (request, env, ctx) => handle(request, env, ctx).catch((e) => err(500, 'internal error', { detail: String(e && e.message || e) })),
  };
}

export default {
  fetch(request, env, ctx) {
    return createApp({ db: env.DB, mailer: mailerFrom(env) }).fetch(request, env, ctx);
  },
  // Weekly monitoring (cron in wrangler.toml: Monday 06:00 UTC).
  async scheduled(event, env, ctx) {
    ctx.waitUntil(runMonitoring({ db: env.DB, mailer: mailerFrom(env) }));
  },
};
