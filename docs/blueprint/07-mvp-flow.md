# 07 — رحلة الـ MVP: رابط واحد ← نظام أعمال ذكي

الخطوات الثمانية المعتمدة، وكل خطوة مربوطة بالـ endpoint والجدول والحدث والمهارة.

| # | الخطوة | الواجهة (apps/web) | API | الجداول | الحدث | المهارة/الأداة |
|---|---|---|---|---|---|---|
| 1 | العميل يضيف رابط نشاطه | `/` (حقل واحد) أو `/app/new` | `POST /public/scans` أو `POST /projects` | `projects`, `analysis_jobs` | `analysis_job.requested` | — |
| 2 | تحليل الموقع والسوق والمنافسين | شاشة تقدم (SSE) | `GET /analysis-jobs/{id}/events` | `page_audits`, `agent_runs` | `analysis_job.audited` | `site-audit` + `business-intelligence` + `competitor-research` |
| 3 | خطة تحسين شاملة | تبويب "الخطة" | `POST /reports/{id}/plans`, `PATCH /plans/{id}` | `plans`, `plan_items` | `plan.requested`, `plan.ready` | `technical-seo` |
| 4 | نموذج هوية وموقع | تبويب "الموقع" + iframe معاينة | `POST /projects/{id}/site-drafts` | `site_drafts` | `site_draft.requested`, `site_draft.ready` | `website-design` + `qa.check_site` |
| 5 | العميل يعتمد | Approval Center | `POST /site-drafts/{id}/publish`, `POST /approvals/{id}/decision` | `approvals`, `audit_log` | `approval.requested`, `approval.decided` | — |
| 6 | النشر بعد التفويض | حالة النشر + رابط | `GET /publications/{id}` | `publications` | `publication.live` | publishing module + `site-host` |
| 7 | SEO وجمع العملاء والمتابعة | تبويب "العملاء" + المراقبة | `POST /public/leads`, `GET /projects/{id}/leads`, `PUT /projects/{id}/monitor` | `leads`, `monitors`, `alerts` | `lead.captured` | monitoring (أسبوعي) |
| 8 | لوحة تحكم واحدة | `/app/projects/{id}` | `GET /projects/{id}` (`ProjectDetail`) | كل ما سبق | — | — |

## 1. من الرابط إلى التقرير
```mermaid
sequenceDiagram
  autonumber
  actor U as العميل
  participant W as apps/web
  participant C as core-api
  participant PG as PostgreSQL
  participant R as Redis Streams
  participant A as agent-runtime
  participant S as Target sites

  U->>W: يلصق الرابط
  W->>C: POST /v1/projects {website_url, start_analysis:true}
  C->>C: validate_url (SSRF rules)
  C->>PG: tx: INSERT projects, analysis_jobs(queued), outbox(analysis_job.requested), audit_log
  C-->>W: 201 {project, analysis_job}
  W->>C: GET /v1/analysis-jobs/{id}/events (SSE)
  C->>R: relay: XADD analysis_job.requested
  R->>C: consumer group core
  C->>S: safe_fetch main + ≤3 competitors (+≤2 samples)
  C->>C: site_audit::analyze_page + compare (deterministic)
  C->>PG: tx: INSERT page_audits, progress=scoring, outbox(analysis_job.audited)
  C-->>W: SSE progress 50%
  R->>A: analysis_job.audited
  A->>C: POST /internal/v1/agent-runs/{orchestrator}/start
  par insights
    A->>C: tool data.read(page_audit) / llm.complete
    Note over A: business-intelligence@1.0.0
  and comparison
    A->>C: tool data.read(report draft) / llm.complete
    Note over A: competitor-research@1.0.0 (explain)
  end
  A->>C: POST /internal/v1/agent-runs/{id}/result (AgentResult)
  C->>C: validate output schema + evidence refs
  C->>PG: tx: INSERT reports(data, summary), job=succeeded, outbox(analysis_job.completed, report.created)
  C-->>W: SSE completed {report_id}
  W->>C: GET /v1/reports/{id}
```
**حالة فشل الذكاء:** إذا agent-runtime فشل أو تجاوز الميزانية → core يحفظ التقرير الحتمي بدون insights، `status=partial`، والواجهة تعرض التقرير مع ملاحظة.

## 2. من التقرير إلى الخطة إلى الموقع
```mermaid
sequenceDiagram
  autonumber
  actor U as العميل
  participant C as core-api
  participant A as agent-runtime
  participant B as site-builder
  participant Q as chromium (QA)
  participant S3 as R2 / S3

  U->>C: POST /v1/reports/{id}/plans {horizon_days:90}
  C-->>U: 202 plan(generating)
  C->>A: plan.requested (stream)
  A->>A: growth-director → seo-specialist (technical-seo)
  A->>C: tool plan.save → result
  C-->>U: plan.ready (alert + SSE)
  U->>C: PATCH /v1/plans/{id} {status:accepted}
  U->>C: POST /v1/projects/{id}/site-drafts {plan_id, locales:[ar,en]}
  C-->>U: 202 site_draft(generating, version n)
  C->>A: site_draft.requested
  A->>A: creative-director (website-design) → BrandKit + SiteSpec
  A->>C: tool site.save_draft
  A->>C: tool site.build_preview
  C->>B: build packages/site-templates with SiteSpec (static export)
  B->>S3: upload sites/preview/<draft_id>/ ; digest = sha256(bundle)
  A->>C: tool qa.check_site
  C->>Q: load preview at 390px/1366px: links, forms, contrast, meta length, RTL, console errors
  Q-->>C: qa_report
  A->>C: result (ready | failed with warnings)
  C-->>U: site_draft.ready {preview_url}
```

## 3. الموافقة والنشر والتراجع
```mermaid
sequenceDiagram
  autonumber
  actor O as Owner/Admin
  participant C as core-api
  participant PG as PostgreSQL
  participant S3 as R2
  participant H as site-host Worker
  participant V as زائر الموقع

  O->>C: POST /v1/site-drafts/{id}/publish
  C->>PG: tx: INSERT approvals(pending, subject_digest), outbox(approval.requested), audit
  C-->>O: 202 {approval} + alert + email
  O->>C: POST /v1/approvals/{id}/decision {approve, subject_digest}
  C->>C: role ∈ {owner,admin}? reauth ≤15min? digest == current?
  C->>PG: tx: approval=approved, audit(approval.decided), outbox(approval.decided)
  C->>C: executor (consumer) — idempotent on approval_id
  C->>PG: INSERT publications(deploying, site_key, previous_publication_id)
  C->>S3: copy preview bundle → sites/live/<hostname>/<publication_id>/ ; inject site_key
  C->>H: KV/R2 pointer: hostname → publication_id (atomic switch)
  C->>PG: publication=live (previous live stays recorded as rollback target), approval=executed, outbox(publication.live)
  V->>H: GET https://<slug>.<sites-domain>/
  H->>S3: serve sites/live/<hostname>/<publication_id>/...
  Note over O,H: Rollback: POST /v1/publications/{id}/rollback → pointer back to previous_publication_id (no new approval: previously approved content), audit
```

## 4. جمع العملاء والمتابعة
```mermaid
sequenceDiagram
  autonumber
  participant V as زائر
  participant H as الموقع المنشور
  participant C as core-api
  participant PG as PostgreSQL
  actor O as العميل
  V->>H: يعبي نموذج التواصل
  H->>C: POST /v1/public/leads {site_key, ..., captcha_token}
  C->>C: Origin == hostname? site_key live? Turnstile? rate limit 20/h/IP/site
  C->>PG: tx(tenant of publication): INSERT leads(new), alert(lead), outbox(lead.captured)
  C-->>H: 202
  C->>O: إيميل + تنبيه داخل التطبيق
  O->>C: PATCH /v1/leads/{id} {status:contacted, next_follow_up_at}
  Note over C: scheduler يومي: leads بـ next_follow_up_at اليوم → تنبيه "متابعة اليوم"
```

## 5. المراقبة الأسبوعية (منقولة من الحي)
scheduler داخل core كل 5 دقائق: `monitors WHERE active AND next_run_at <= now()` → ينشئ `analysis_job(trigger=monitor)` بدون مهارات LLM (حتمي فقط، تكلفة 0) → `diff` مع آخر job ناجح (نفس `diffScans`: مشاكل جديدة/محلولة/تغير الدرجة) → `alerts(kind=change|fetch_failed)` + إيميل إذا `users.email_alerts`. `next_run_at += 7 days` (افتراضياً الاثنين 06:00 UTC كما الحي).

## 6. لوحة التحكم الواحدة (`/app/projects/{id}`)
بطاقات من `ProjectDetail`: الدرجة الحالية + اتجاهها (من آخر jobs)، أهم 3 مشاكل، تقدم الخطة (done/total)، حالة الموقع (draft/pending approval/live + رابط)، موافقات معلقة، leads جديدة + متابعات اليوم، آخر التنبيهات. كل البطاقات عربي RTL افتراضياً مع تبديل للإنجليزي.

## 7. معايير "الرحلة تشتغل" (Definition of Done للـ MVP)
1. مستخدم جديد من الرابط إلى موقع منشور في **أقل من 15 دقيقة** (منها انتظار نظام < 5 دقائق).
2. لا يُنشر أي شيء بدون صف `approvals` بحالة `approved` و`subject_digest` مطابق (اختبار e2e + فحص قاعدة).
3. نموذج التواصل في الموقع المنشور ينشئ lead يظهر في اللوحة خلال < 5 ثوانٍ.
4. التقرير يُعرض حتى لو فشلت كل مهارات الذكاء (partial).
5. تكلفة الرحلة ≤ 1.00$ (من `agent_runs`).
