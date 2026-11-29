# 02 — Core API (Rust / Axum)

الخدمة `services/core-api` (binary `nexora-core`) = **Modular monolith**: process واحد فيه HTTP API + outbox relay + scheduler + tool gateway. كل module له حدود واضحة ولا يقرأ جداول module آخر مباشرة إلا عبر واجهته.

## 1. هيكل الكود

```
services/core-api/src/
├── main.rs                 # config, tracing, build AppState, spawn tasks, serve
├── config.rs               # env -> Config (figment), validated at boot
├── state.rs                # AppState { db: PgPool, redis, s3, http, llm_cfg, clock }
├── http/
│   ├── router.rs           # /v1 routes, /internal/v1 routes, /healthz, /readyz
│   ├── extract.rs          # AuthCtx, TenantTx (begins tx + SET LOCAL), Idempotency, RequestId
│   ├── error.rs            # ApiError -> application/problem+json
│   ├── middleware.rs       # request id, tracing span, CORS, CSRF (cookie auth), body limit 1MB
│   └── openapi.rs          # utoipa doc; `nexora-core openapi` prints YAML
├── modules/
│   ├── auth/               # signup, login, sessions, password reset, legacy PBKDF2 upgrade
│   ├── tenancy/            # tenants, memberships, active tenant, RBAC policy table
│   ├── projects/           # projects, competitors
│   ├── analysis/           # analysis_jobs, page_audits, orchestration of the deterministic pipeline
│   ├── reports/            # reports, HTML/PDF render, share links
│   ├── plans/              # plans, plan_items
│   ├── sites/              # site_drafts, preview build, QA
│   ├── approvals/          # Approval Center: request, decide, expire, execute dispatch
│   ├── publishing/         # publications, deploy to R2 + site-host, rollback
│   ├── leads/              # leads, notes, public capture
│   ├── monitoring/         # monitors, scheduler, diff, alerts
│   ├── agents/             # agent_runs, tool_calls, Tool Gateway, budgets
│   ├── notifications/      # email (provider adapter), in-app alerts
│   └── audit/              # audit_log writer (append-only)
├── events/
│   ├── outbox.rs           # enqueue(tx, Event) — same tx as state change
│   ├── relay.rs            # task: outbox -> Redis Stream `nexora:events`
│   ├── consumer.rs         # core's own consumer group `core` (e.g. agent results -> state)
│   └── topics.rs           # enum Topic + payload structs (serde, schemars)
├── ratelimit.rs            # Redis sliding window
└── db.rs                   # pool, TenantTx helper, migrations check
```

كل module فيه: `routes.rs` (handlers)، `service.rs` (منطق العمل)، `repo.rs` (SQLx queries)، `model.rs` (types)، `policy.rs` (من يقدر يسوي إيش).

## 2. نموذج العزل (Tenancy)

- كل طلب موثّق ينتج `AuthCtx { user_id, tenant_id, role, session_id }`.
- extractor `TenantTx` يبدأ transaction وينفذ:
  ```sql
  SELECT set_config('app.tenant_id', $1, true);  -- local to the tx
  ```
  ثم يمرر `&mut Transaction` للـ service. **لا يوجد** مسار في الكود ينفذ SQL على جداول المستأجر خارج `TenantTx` (lint مخصص: grep في CI يمنع `pool.execute` / `query!(...).fetch(&pool)` داخل `modules/*/repo.rs` إلا في auth).
- الاتصال يستخدم الدور `nexora_app` (NOBYPASSRLS). إذا نُسي `set_config` → صفر صفوف (fail closed) — مُختبر في 08.
- المهام الخلفية (relay، scheduler، consumers) تستخدم `nexora_worker` وتضبط `app.tenant_id` من الحدث قبل أي كتابة. الـ relay وحده يضبط `app.role = 'outbox_relay'`.
- **المستأجر العام `public`** (slug `public`, kind business) يملك الفحوص المجانية بدون حساب. الوصول لها فقط عبر `share_key`. عند `claim` تُنسخ (project + job + audits + report) إلى مستأجر المستخدم.

## 3. المصادقة (Auth)

| العنصر | التفصيل |
|---|---|
| كلمة المرور | argon2id (m=19456 KiB, t=2, p=1) — PHC string في `users.password_hash`. حد أدنى 10 أحرف + فحص ضد قائمة كلمات شائعة (top 10k). |
| ترحيل المستخدمين القدامى | إذا `password_hash IS NULL AND legacy_pbkdf2_hash IS NOT NULL`: تحقق PBKDF2-SHA256 (100,000 iteration، salt hex، 32 بايت) بمقارنة constant-time → عند النجاح احسب argon2id، خزنه، وامسح الحقول القديمة. |
| الجلسة | token = 32 بايت عشوائي (base64url). يُخزن `sha256(token)` في `sessions.token_hash`. مدة 30 يوم (مثل الحالي)، sliding: تجديد `expires_at` إذا بقي أقل من 7 أيام. |
| الويب | cookie `nx_session` (HttpOnly, Secure, SameSite=Lax, Domain=`SESSION_COOKIE_DOMAIN`). الطلبات غير الآمنة تحتاج header `X-CSRF-Token` = قيمة cookie `nx_csrf` (double-submit). |
| API/جوال | `Authorization: Bearer <token>`. |
| Re-auth للموافقات | `POST /approvals/{id}/decision` بقرار approve يتطلب أن الجلسة سجّلت دخول خلال آخر 15 دقيقة (`sessions.created_at` أو حقل `reauth_at` لاحقاً)، وإلا 403 `code=forbidden` مع `detail="reauth_required"`. |
| Reset | token 32 بايت، صلاحية ساعة، استخدام واحد، يلغي كل الجلسات (نفس منطق الحي بـ claim ذري: `UPDATE ... WHERE used_at IS NULL AND expires_at > now() RETURNING user_id`). |
| حماية | rate limit: 10 محاولات/15 دقيقة لكل IP على كل `/auth/*`؛ نفس رسالة الخطأ لبريد خاطئ أو كلمة مرور خاطئة؛ Turnstile على signup. |

## 4. الصلاحيات (RBAC)

جدول السياسات (`modules/tenancy/policy.rs`)، يُختبر جدولياً:

| الإجراء | owner | admin | member | viewer | agent (عبر Tool Gateway) |
|---|---|---|---|---|---|
| قراءة المشاريع/التقارير/الخطط/المسودات | ✅ | ✅ | ✅ | ✅ | ✅ (مستأجره فقط، عبر `data.read`) |
| إنشاء مشروع / بدء تحليل / توليد خطة أو موقع | ✅ | ✅ | ✅ | ❌ | ❌ (core ينشئ المهام) |
| تعديل حالة plan_items / leads | ✅ | ✅ | ✅ | ❌ | ❌ |
| طلب نشر (`publish`) | ✅ | ✅ | ✅ | ❌ | ✅ (طلب فقط، L2) |
| **قرار موافقة** | ✅ | ✅ | ❌ | ❌ | ❌ أبداً |
| Rollback | ✅ | ✅ | ❌ | ❌ | ❌ |
| إعدادات المستأجر / الأعضاء / audit log | ✅ | ✅ (عدا حذف owner) | ❌ | ❌ | ❌ |
| أي إجراء L3 | ❌ في الـ MVP (غير موجود كـ endpoint) | | | | ❌ |

`users.is_platform_admin` يفتح `apps/admin` فقط (اتصال بـ `nexora_admin`، قراءة).

## 5. Approval Center

### دورة الحياة
```
pending ──approve──▶ approved ──executor──▶ executed
   │                    └──(execution fails)──▶ approved (publication.status=failed, retry allowed)
   ├──reject──▶ rejected
   ├──(expires_at)──▶ expired      (scheduler كل 5 دقائق)
   └──(subject changed / new request)──▶ cancelled
```

### القواعد
1. الطلب ينشئ صف `approvals` مع **`subject_digest`** = sha256 لما سيُنفذ بالضبط (لـ `publish_site`: sha256 لملف الـ bundle المبني). الواجهة تعرض الـ digest المختصر + ملخص الأثر (`impact`: hostname، عدد الصفحات، هل يستبدل نشر سابق).
2. القرار يرسل `subject_digest`؛ إذا لا يطابق الحالي → 409 `approval_digest_mismatch` (يمنع الموافقة على مسودة تغيرت بعد العرض).
3. القرار في transaction واحدة: تحديث الحالة + `audit_log` (`approval.decided`) + outbox `approval.decided`.
4. المنفذ (executor) مستهلك للحدث `approval.decided` بقرار approve: يتحقق مرة ثانية من الحالة والـ digest، ينفذ، ثم `status=executed`. **التنفيذ idempotent** بمفتاح `approval_id` (`publications.approval_id UNIQUE`).
5. الوكلاء يقدرون **يطلبون** فقط (`approval.request` tool، و`autonomy_level=2`)، وما في أي tool للقرار.
6. تنبيه داخل التطبيق (`alerts.kind = approval_pending`) + إيميل لأصحاب الدور owner/admin.

## 6. Audit Log
- يُكتب في نفس transaction للإجراء (`audit::record(tx, AuditEntry)`).
- أحداث إلزامية: `auth.signup`, `auth.login`, `auth.login_failed` (بدون tenant)، `auth.password_reset`، `tenant.updated`، `member.*`، `project.created/archived`، `analysis_job.requested`، `report.shared/unshared`، `plan.accepted`، `site_draft.requested`، `approval.requested/decided/expired`، `publication.live/failed/rolled_back`، `lead.exported`، `monitor.enabled/disabled`، وكل `tool_call` بحالة `denied`.
- `data` منقّح: لا كلمات مرور، لا tokens، لا محتوى leads كامل (فقط lead_id).
- الجدول append-only بقيد trigger (مُختبر). الاحتفاظ: 400 يوم ثم أرشفة إلى S3.

## 7. Event Bus

### المسار
```
state change + INSERT outbox_events  (same tx)
        │
 relay task (every 250ms, batch 100, SELECT ... FOR UPDATE SKIP LOCKED)
        ▼
 Redis Stream  nexora:events   (XADD, MAXLEN ~ 1,000,000)
        │
 consumer groups:  core | agent-runtime | notifications
        ▼
 handler checks processed_events(consumer, event_id) → process → insert processed_events → XACK
```

- التسليم **at-least-once**؛ كل مستهلك idempotent عبر `processed_events`.
- إعادة المحاولة: رسائل pending أكثر من 60 ثانية تُستعاد بـ `XAUTOCLAIM`؛ بعد 5 محاولات → stream `nexora:events:dlq` + تنبيه.
- شكل الرسالة في Redis: `{event_id, topic, tenant_id, aggregate_type, aggregate_id, schema_version, payload(json), created_at}`.

### المواضيع (Topics) في v1
| Topic | المنتج | المستهلك | payload |
|---|---|---|---|
| `project.created` | core | — (analytics) | `{project_id}` |
| `analysis_job.requested` | core | core (deterministic pipeline) | `{job_id, project_id, trigger}` |
| `analysis_job.audited` | core | agent-runtime (orchestrator) | `{job_id, main_page_audit_id, competitor_page_audit_ids[], sample_page_audit_ids[]}` |
| `analysis_job.completed` / `analysis_job.failed` | core | notifications, monitoring | `{job_id, report_id?, error_code?}` |
| `report.created` | core | — | `{report_id, job_id}` |
| `plan.requested` | core | agent-runtime | `{plan_id, report_id, horizon_days}` |
| `plan.ready` | core | notifications | `{plan_id}` |
| `site_draft.requested` | core | agent-runtime | `{site_draft_id, plan_id, locales, brief}` |
| `site_draft.ready` | core | notifications | `{site_draft_id, preview_url}` |
| `approval.requested` / `approval.decided` | core | notifications / approvals executor | `{approval_id, action, decision?}` |
| `publication.live` / `publication.failed` | core | notifications, monitoring | `{publication_id, public_url?}` |
| `lead.captured` | core | notifications | `{lead_id, project_id}` |
| `agent_run.finished` | core (عند استلام النتيجة) | core consumer (يطبق النتيجة) | `{agent_run_id, status}` |

## 8. مسار التحليل الحتمي (داخل core)
عند `analysis_job.requested`:
1. `status=running`, `progress={step:fetching_main,pct:10}`.
2. `safe_fetch::fetch_page(main)` → إذا فشل: job `failed` (`error_code=fetch_failed`) — نفس سلوك الحي (422).
3. جلب المنافسين (≤3) بالتوازي (`fetching_competitors`)، وعينات المقالات (≤2) إذا الـ profile `editorial`.
4. `site_audit::analyze_page` لكل صفحة → `page_audits` (`rubric_version = site-audit@1.0.0`)، ثم `compare_with_competitors`.
5. outbox `analysis_job.audited` → agent-runtime يشغّل orchestrator (insights + شرح المقارنة).
6. عند `agent_run.finished` للـ orchestrator: core يبني `reports.data` (حتمي + insights)، يتحقق بـ `business-report.schema.json`، يحفظ، `status=succeeded` (أو `partial` إذا فشل جزء الذكاء — **التقرير الحتمي يُحفظ دائماً حتى لو فشل النموذج**).
7. تحديث التقدم يُنشر عبر SSE (`/analysis-jobs/{id}/events`) من Redis pub/sub `job:{id}`.

## 9. صيغة الأخطاء
RFC 9457 `application/problem+json`:
```json
{
  "type": "https://docs.nexora.example/errors/url_not_allowed",
  "title": "URL not allowed",
  "status": 400,
  "code": "url_not_allowed",
  "detail": "private/reserved IP not allowed",
  "instance": "/v1/projects",
  "request_id": "01JF3Z...",
  "errors": [{ "field": "website_url", "message": "private/reserved IP not allowed" }]
}
```
| code | HTTP | متى |
|---|---|---|
| `validation_failed` | 400 | body/params غير صالحة |
| `url_not_allowed` | 400 | `validate_url` رفض (مع السبب الأصلي في detail) |
| `unauthenticated` | 401 | |
| `forbidden` | 403 | الدور لا يسمح / reauth_required |
| `not_found` | 404 | (يشمل موارد مستأجر آخر — لا نكشف وجودها) |
| `conflict` | 409 | تكرار، حالة غير مناسبة |
| `approval_digest_mismatch` | 409 | |
| `fetch_failed` | 422 | الموقع لا يُجلب |
| `approval_required` | 202/409 | محاولة إجراء L2 بدون موافقة |
| `plan_limit_reached` | 429 | حدود الخطة (10 مواقع مراقبة…) |
| `rate_limited` | 429 | مع header `Retry-After` و`retry_after_seconds` |
| `budget_exceeded` | 402 | ميزانية الذكاء الشهرية للمستأجر انتهت |
| `internal` | 500 | **بدون** تفاصيل داخلية (الحي حالياً يرجع `detail: e.message` — يُلغى) |

## 10. Rate limiting (Redis)
مفتاح `rl:{scope}:{id}:{window}` بـ sliding window (sorted set أو GCRA). نفس الأرقام الحالية (00 §4) + `public_leads: 20/hour/IP/site`. Headers: `RateLimit-Limit`, `RateLimit-Remaining`, `Retry-After`.

## 11. Observability
- `tracing` + OpenTelemetry (OTLP) → collector → Grafana/Tempo/Loki (أو مزود مُدار).
- كل span يحمل `request_id`, `tenant_id`, `correlation_id`.
- Metrics: `http_requests_total{route,status}`, `http_latency_seconds`, `outbox_lag_seconds`, `stream_pending{group}`, `analysis_job_duration_seconds{status}`, `agent_cost_usd_micros_total{agent,skill}`, `tool_calls_total{tool,status}`.
- SLO للـ MVP: p95 للـ API (بدون التحليل) < 300ms؛ analysis job p95 < 90s؛ outbox lag p99 < 5s.
