# 03 — عقود الـ API (API Contracts)

العقد الرسمي: **[openapi.yaml](openapi.yaml)** (OpenAPI 3.1، صالح بـ openapi-spec-validator). هذا الملف يشرح القواعد والأمثلة، ويوثّق الـ **API الداخلي** بين core-api و agent-runtime (غير منشور للعامة).

## 1. قواعد عامة
- Base: `/v1`. JSON UTF-8. الحقول بـ `snake_case`. التواريخ ISO-8601 UTC.
- المعرفات UUIDv7.
- الطلبات الطويلة (تحليل، خطة، موقع) **async**: ترجع `202` بالمورد وحالته (`queued`/`generating`)، والعميل يتابع عبر GET أو SSE.
- `Idempotency-Key` على POST اللي تنشئ موارد: نفس المفتاح + نفس body خلال 24 ساعة → نفس الرد؛ body مختلف → 409.
- Pagination: `?cursor=&limit=` (افتراضي 20، أقصى 100) → `{ items, next_cursor }`.
- موارد مستأجر آخر ترجع **404** (ما نكشف وجودها).
- اللغة: `?lang=ar|en` للتقارير؛ باقي الردود بيانات (الواجهة تترجم).

## 2. قائمة العمليات (مولدة من openapi.yaml)

| Method | Path | Tag | Auth | الوصف |
|---|---|---|---|---|
| `GET` | `/healthz` | health | public | Liveness |
| `GET` | `/readyz` | health | public | Readiness (Postgres + Redis reachable, migrations applied) |
| `POST` | `/auth/signup` | auth | public | Create user + tenant (owner) and start a session |
| `POST` | `/auth/login` | auth | public | Email + password login (legacy PBKDF2 hashes from live NEXORA are verified then upgraded to argon2id) |
| `POST` | `/auth/logout` | auth | session | Revoke current session |
| `POST` | `/auth/password-reset/request` | auth | public | Send a reset link (same response whether or not the account exists) |
| `POST` | `/auth/password-reset/confirm` | auth | public | Set new password with a single-use token; revokes all sessions |
| `GET` | `/me` | auth | session | Current user, active tenant, role and memberships |
| `PUT` | `/me/active-tenant` | auth | session | Switch active tenant (must be a member) |
| `GET` | `/tenant` | tenants | session | Active tenant |
| `PATCH` | `/tenant` | tenants | session | Update tenant name/locale (owner, admin) |
| `GET` | `/tenant/members` | tenants | session | List members |
| `GET` | `/tenant/audit-log` | tenants | session | Tenant audit log (owner, admin) |
| `GET` | `/projects` | projects | session | List projects |
| `POST` | `/projects` | projects | session | Create project from one link (optionally starts analysis immediately) |
| `GET` | `/projects/{project_id}` | projects | session | Project with latest report/plan/site/publication pointers (dashboard) |
| `PATCH` | `/projects/{project_id}` | projects | session | Update name/industry/site_profile/locale |
| `DELETE` | `/projects/{project_id}` | projects | session | Archive project (soft) |
| `GET` | `/projects/{project_id}/competitors` | projects | session | List competitors |
| `PUT` | `/projects/{project_id}/competitors` | projects | session | Replace competitor list (max 3) |
| `GET` | `/projects/{project_id}/analysis-jobs` | analysis | session | Analysis job history |
| `POST` | `/projects/{project_id}/analysis-jobs` | analysis | session | Start analysis (site + competitors). Async; returns 202 with job. |
| `GET` | `/analysis-jobs/{job_id}` | analysis | session | Job status + progress (+ report_id when succeeded) |
| `GET` | `/analysis-jobs/{job_id}/events` | analysis | session | Server-Sent Events stream of job progress (event types progress, completed, failed) |
| `GET` | `/reports/{report_id}` | reports | session | Report JSON |
| `GET` | `/reports/{report_id}/html` | reports | session | Standalone HTML report (RTL for ar) |
| `GET` | `/reports/{report_id}/pdf` | reports | session | PDF report |
| `POST` | `/reports/{report_id}/share` | reports | session | Create/rotate a public share link (returns key once) |
| `DELETE` | `/reports/{report_id}/share` | reports | session | Revoke public share link |
| `POST` | `/reports/{report_id}/plans` | plans | session | Generate an action plan from a report (async; technical-seo skill) |
| `GET` | `/plans/{plan_id}` | plans | session | Plan with items |
| `PATCH` | `/plans/{plan_id}` | plans | session | Accept the plan (status draft -> accepted) |
| `PATCH` | `/plans/{plan_id}/items/{item_id}` | plans | session | Update item status |
| `GET` | `/projects/{project_id}/site-drafts` | sites | session | List site drafts (versions) |
| `POST` | `/projects/{project_id}/site-drafts` | sites | session | Generate brand + site prototype from an accepted plan (async; website-design skill) |
| `GET` | `/site-drafts/{site_draft_id}` | sites | session | Site draft with brand, site spec, QA report and preview URL |
| `POST` | `/site-drafts/{site_draft_id}/publish` | publishing | session | Request publishing. Creates an approval (Level 2). Nothing is published until approved. |
| `GET` | `/approvals` | approvals | session | Approval Center list |
| `GET` | `/approvals/{approval_id}` | approvals | session | Approval detail (what exactly will happen, impact, digest) |
| `POST` | `/approvals/{approval_id}/decision` | approvals | session | Approve or reject (owner/admin only; requires recent re-auth for approve) |
| `GET` | `/publications/{publication_id}` | publishing | session | Publication status |
| `POST` | `/publications/{publication_id}/rollback` | publishing | session | Roll back to the previous live publication (owner/admin; audited; no approval needed because it restores an already-approved state) |
| `GET` | `/projects/{project_id}/leads` | leads | session | List leads |
| `POST` | `/projects/{project_id}/leads` | leads | session | Add lead manually |
| `PATCH` | `/leads/{lead_id}` | leads | session | Update status / assignee / next follow-up |
| `POST` | `/leads/{lead_id}/notes` | leads | session | Add note |
| `PUT` | `/projects/{project_id}/monitor` | monitoring | session | Enable/disable weekly monitoring (max 10 active per tenant on free plan) |
| `GET` | `/alerts` | monitoring | session | In-app alerts |
| `POST` | `/alerts/{alert_id}/read` | monitoring | session | Mark alert read |
| `POST` | `/public/scans` | public | public | Anonymous one-link scan (landing page). 10/hour per IP. Creates a job in the shared "public" tenant; result reachable only with the returned share key. |
| `GET` | `/public/scans/{job_id}` | public | public | Poll anonymous scan; includes report when done |
| `POST` | `/public/scans/{job_id}/claim` | public | session | Signed-in user claims an anonymous scan into a new project of their tenant |
| `GET` | `/public/reports/{report_id}` | public | public | Shared report (HTML) |
| `POST` | `/public/leads` | public | public | Lead capture from a published NEXORA site. Authenticated by site_key + Origin check + Turnstile + rate limit (20/hour/IP/site). |

_54 operations on 44 paths._

## 3. أمثلة

### 3.1 إنشاء مشروع من رابط واحد
```http
POST /v1/projects
Idempotency-Key: 6b1f0c1e-onboarding
Content-Type: application/json

{ "website_url": "https://example-clinic.com", "locale": "ar", "competitor_urls": [], "start_analysis": true }
```
```http
201 Created
{
  "project": { "id": "0193a1b2-...", "name": "عيادة المثال", "website_url": "https://example-clinic.com/", "domain": "example-clinic.com",
               "industry": null, "site_profile": null, "locale": "ar", "status": "active", "created_at": "2026-12-01T09:00:00Z" },
  "analysis_job": { "id": "0193a1b2-...", "project_id": "0193a1b2-...", "trigger": "user", "status": "queued",
                    "progress": { "step": "queued", "pct": 0 }, "report_id": null, "created_at": "2026-12-01T09:00:00Z" }
}
```

### 3.2 متابعة التقدم (SSE)
```
GET /v1/analysis-jobs/0193a1b2-.../events
Accept: text/event-stream

event: progress
data: {"step":"fetching_competitors","pct":35}

event: progress
data: {"step":"writing_insights","pct":75}

event: completed
data: {"status":"succeeded","report_id":"0193a1c9-..."}
```
أنواع الأحداث: `progress`, `completed` (`succeeded`|`partial`), `failed` (Problem). heartbeat تعليق `: ping` كل 15 ثانية.

### 3.3 طلب نشر ثم الموافقة
```http
POST /v1/site-drafts/0193b0.../publish
{}
→ 202 { "approval": { "id": "0193b1...", "action": "publish_site", "level": 2, "subject_type": "site_draft",
        "subject_id": "0193b0...", "subject_digest": "9f2c…e1a0", "status": "pending",
        "impact": { "hostname": "example-clinic.sites.nexora.example", "pages": 6, "replaces_publication_id": null },
        "expires_at": "2026-12-08T09:30:00Z", ... } }

POST /v1/approvals/0193b1.../decision
{ "decision": "approve", "subject_digest": "9f2c…e1a0", "note": "تمام" }
→ 200 { "id": "0193b1...", "status": "approved", "decided_by": "...", ... }
```
بعدها `GET /v1/projects/{id}` يرجع `live_publication.status = deploying` ثم `live`.

### 3.4 نموذج التواصل في الموقع المنشور
```http
POST /v1/public/leads
Origin: https://example-clinic.sites.nexora.example
{ "site_key": "sk_pub_…", "name": "سارة", "phone": "+9665…", "message": "أبغى موعد", "consent": true,
  "captcha_token": "…", "page_url": "https://example-clinic.sites.nexora.example/contact" }
→ 202
```
التحقق: `site_key` يطابق `publications.site_key` بحالة `live` **و** `Origin` = `hostname` النشر **و** Turnstile صالح **و** rate limit. الرد دائماً 202 بدون تفاصيل (حتى لا يُستخدم للتحقق من المفاتيح)، والـ spam يُعلّم `status=spam`.

### 3.5 خطأ
```http
POST /v1/projects
{ "website_url": "http://192.168.1.10" }
→ 400 application/problem+json
{ "type": "https://docs.nexora.example/errors/url_not_allowed", "title": "URL not allowed", "status": 400,
  "code": "url_not_allowed", "detail": "private/reserved IP not allowed", "request_id": "01JF..." }
```

## 4. API داخلي: core-api ↔ agent-runtime

- Base: `/internal/v1` على شبكة خاصة فقط (لا يُعرض عبر الـ ingress العام).
- Auth: `Authorization: Bearer ${INTERNAL_API_TOKEN}` + header `X-Agent-Run-Id` (يجب أن يكون run بحالة `running`).
- كل طلب يُنفذ داخل `TenantTx` بمستأجر الـ run (يُقرأ من `agent_runs`, **ليس من الطلب**).

| Method | Path | Body | Response | ملاحظات |
|---|---|---|---|---|
| `POST` | `/internal/v1/agent-runs` | `AgentTask` بدون `task_id` (للمهام الفرعية) | `{ task_id }` | ينشئ child run؛ يتحقق أن الـ agent الأب مسموح له بهذا الـ child (من `agents/*/agent.yaml`) وأن الميزانية تكفي |
| `POST` | `/internal/v1/agent-runs/{id}/start` | `{ model_provider, model }` | `AgentTask` | يضبط `running`, `started_at` |
| `POST` | `/internal/v1/tool-calls` | `ToolCall` ([schema](schemas/tool-call.schema.json)) | `ToolCallResult` | **Tool Gateway** — انظر 05 §4 |
| `POST` | `/internal/v1/agent-runs/{id}/result` | `AgentResult` ([schema](schemas/agent-result.schema.json)) | `204` | يتحقق من output ضد schema المهارة، يحفظ، يكتب outbox `agent_run.finished` |
| `POST` | `/internal/v1/agent-runs/{id}/heartbeat` | `{ step, pct }` | `204` | يُترجم إلى progress للـ job (SSE) |

ورود المهام إلى agent-runtime **عبر Redis Stream** (مجموعة `agent-runtime`) لمواضيع: `analysis_job.audited`, `plan.requested`, `site_draft.requested`. agent-runtime لا يستقبل HTTP من الخارج إلا `/healthz` و`/metrics`.
