# 04 — قاعدة البيانات (PostgreSQL)

المخطط الكامل: **[04-database.sql](04-database.sql)** — يُنسخ كما هو إلى `services/core-api/migrations/0001_init.sql`.
**تم التحقق:** طُبّق على PostgreSQL 16.2 (26 جدولاً في schema `app`) واختبار RLS نجح (انظر §5).

## 1. الاختيارات
- schema واحد `app`. لا extensions مطلوبة (`gen_random_uuid()` و`sha256()` مدمجة). الإيميل يُخزن lower-case بقيد CHECK بدل `citext` (يشتغل على أي Postgres مُدار).
- الأنواع المعددة = `text` + `CHECK` (أسهل في migrations من `CREATE TYPE`).
- JSON = `jsonb`، والتحقق من شكله في التطبيق عبر JSON Schemas (`schemas/`، `06-skills/*/schema.json`).
- المعرفات UUIDv7 من التطبيق؛ `DEFAULT gen_random_uuid()` احتياطي فقط.
- `pgvector`: **غير مطلوب في v1**. يدخل في migration لاحقة عند الحاجة (بحث دلالي في المحتوى/المعرفة).

## 2. الجداول (26)

| المجموعة | الجداول | RLS |
|---|---|---|
| الهوية والعزل | `tenants`, `tenant_links`, `users`, `memberships`, `sessions`, `password_resets` | `tenants` (self)، `memberships` ✅؛ الباقي عبر auth module فقط |
| المشاريع | `projects`, `competitors` | ✅ |
| التحليل | `analysis_jobs`, `page_audits`, `reports` | ✅ |
| الخطط | `plans`, `plan_items` | ✅ |
| المواقع | `site_drafts` | ✅ |
| الوكلاء | `agent_runs`, `tool_calls` | ✅ |
| الموافقات والنشر | `approvals`, `publications` | ✅ |
| العملاء | `leads`, `lead_notes` | ✅ |
| المراقبة | `monitors`, `alerts` | ✅ |
| المنصة | `audit_log` (append-only)، `outbox_events`، `processed_events`، `idempotency_keys` | `audit_log`/`outbox_events` بسياسات خاصة، `idempotency_keys` ✅ |

### علاقات أساسية (ERD مختصر)
```mermaid
erDiagram
  tenants ||--o{ memberships : has
  users ||--o{ memberships : has
  tenants ||--o{ projects : owns
  projects ||--o{ competitors : has
  projects ||--o{ analysis_jobs : runs
  analysis_jobs ||--o{ page_audits : produces
  analysis_jobs ||--|| reports : produces
  reports ||--o{ plans : basis_for
  plans ||--o{ plan_items : contains
  plans ||--o{ site_drafts : drives
  site_drafts ||--o{ approvals : "subject of"
  approvals ||--o| publications : authorizes
  publications ||--o{ leads : captures
  projects ||--o| monitors : watched_by
  monitors ||--o{ alerts : raises
  agent_runs ||--o{ tool_calls : makes
  agent_runs ||--o{ agent_runs : parent_of
```

## 3. حالات الكيانات (state machines)
| الكيان | الحالات | الانتقالات المسموحة |
|---|---|---|
| `analysis_jobs.status` | queued → running → succeeded \| partial \| failed; queued/running → cancelled | partial = التقرير الحتمي محفوظ لكن insights فشلت |
| `plans.status` | generating → draft → accepted; draft → superseded (خطة أحدث); generating → failed | |
| `site_drafts.status` | generating → ready \| failed; ready → approved \| rejected; approved → published; أي → superseded | نسخة جديدة = `version+1` |
| `approvals.status` | pending → approved \| rejected \| expired \| cancelled; approved → executed | قيد CHECK يربط `decided_at` بالحالة |
| `publications.status` | pending → deploying → live \| failed; live → rolled_back | فهرس unique: نشر `live` واحد لكل hostname |
| `leads.status` | new → contacted → qualified → won \| lost; أي → spam | |

الانتقالات تُفرض في `service.rs` بدالة `transition(from, to)` تُختبر جدولياً، وكل تحديث يستخدم `WHERE status = $from` (optimistic) ويفشل بـ 409 لو تغيرت.

## 4. Migrations (SQLx)
- المجلد: `services/core-api/migrations/`، تسمية `NNNN_description.sql` (forward-only؛ لا down migrations في الإنتاج — التراجع = migration جديدة).
- تُشغَّل بدور `nexora_owner` عند النشر (`sqlx migrate run`) قبل تشغيل النسخة الجديدة؛ core-api يرفض الإقلاع إذا `_sqlx_migrations` ناقص (`/readyz` = 503).
- `cargo sqlx prepare` يولّد `.sqlx/` (queries مُتحقق منها وقت الترجمة) — CI يتحقق أنه محدث.
- قاعدة: تغيير مدمّر (حذف عمود) على مرحلتين: (1) إيقاف الاستخدام في الكود ونشره، (2) migration الحذف في إصدار لاحق.
- الأدوار (`nexora_owner/app/worker/admin`) تُنشأ بسكربت infrastructure (`infrastructure/compose/initdb/00_roles.sql` محلياً، Terraform/يدوي في الإنتاج) **وليس** داخل migrations. بعد كل migration: `GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA app TO nexora_app, nexora_worker;` مع **سحب** `UPDATE, DELETE` على `audit_log`.

## 5. RLS — كيف يشتغل وكيف اختبرناه
```sql
-- في كل transaction من core-api:
SELECT set_config('app.tenant_id', '<tenant uuid>', true);
-- السياسة على كل جدول مستأجر:
USING (tenant_id = app.current_tenant_id()) WITH CHECK (tenant_id = app.current_tenant_id())
```
`FORCE ROW LEVEL SECURITY` مفعل حتى على مالك الجدول. نتيجة اختبار فعلي على PG 16.2 (بدور `nexora_app` غير مستثنى):
| الحالة | النتيجة |
|---|---|
| المستأجر A يقرأ `projects` | يشوف `a.com` فقط ✅ |
| المستأجر A يُدخل صفاً بـ `tenant_id` = B | مرفوض (`InsufficientPrivilege`) ✅ |
| بدون `app.tenant_id` | 0 صفوف ✅ (fail closed) |
| `UPDATE audit_log` | مرفوض: `audit_log is append-only` ✅ |

هذا الاختبار يدخل CI كـ `services/core-api/tests/rls.rs` (انظر 08).

## 6. الفهارس والأداء
- كل FK مستخدم في استعلامات القوائم له فهرس (`project_id, created_at DESC`).
- فهارس جزئية: `analysis_jobs(status) WHERE status IN ('queued','running')`، `monitors(next_run_at) WHERE active`، `outbox_events(id) WHERE published_at IS NULL`، `leads(tenant_id, next_follow_up_at)` للمتابعات.
- تقديرات حجم MVP (1,000 مستأجر): `page_audits` ~ 4 صفوف/تحليل × 10 تحليلات/شهر × 1,000 = 40k صف/شهر (~ 20KB لكل صف jsonb) → ~ 1GB/سنة. لا حاجة لـ partitioning في v1؛ `audit_log` و`outbox_events` مرشحة للـ partitioning الشهري لاحقاً.
- تنظيف: `outbox_events` المنشورة أقدم من 7 أيام تُحذف يومياً؛ `processed_events` أقدم من 14 يوماً؛ `idempotency_keys` أقدم من 24 ساعة؛ `sessions` المنتهية.

## 7. ترحيل بيانات D1 الحالية (`database/migrate_d1/`)
1. `wrangler d1 export nexora --remote --output nexora-d1.sql` (بواسطة Ansy أو CI بتوكن مقيد).
2. السكربت يحمّل الـ export في SQLite محلي، ثم يكتب إلى Postgres بدور `nexora_owner`. RLS **تنطبق** عليه أيضاً بسبب `FORCE ROW LEVEL SECURITY`، فالسكربت يضبط `app.tenant_id` لكل مستأجر أثناء إدخال بياناته.
3. التحويلات:
   - `tenants.id` (`tenant_xxx`) → UUIDv7 جديد، `legacy_d1_id` = القديم. `slug` = slugify(name) + لاحقة رقمية عند التكرار.
   - `users` → `users` (email lower-case، `legacy_pbkdf2_hash/salt` من `password_hash/password_salt`) + `memberships(role)`.
   - `businesses` → `projects`؛ `monitors.url` بدون مشروع → مشروع جديد باسم الدومين.
   - `scans` → `analysis_jobs` (`trigger` = `monitor` إذا `monitor_id`، `public` إذا `tenant_id IS NULL`، وإلا `user`)؛ `report_key` → `share_key_hash = sha256(report_key)`؛ scans بدون مستأجر → المستأجر `public`.
   - `audits` → `page_audits` (`rubric_version` = `site-audit@legacy-v13`).
   - `reports.report_json` → `reports.data` (تحويل camelCase→snake_case بخريطة ثابتة)، `html` → S3 `reports/legacy/<id>.html`.
   - `alerts`, `agent_runs` كما هي مع تحويل المعرفات؛ `approvals` القديمة → `cancelled`.
4. التحقق: أعداد الصفوف لكل جدول + عينة 20 تقرير تُفتح من الرابط القديم وتعرض نفس الدرجة.
5. idempotent: إعادة التشغيل تتخطى أي صف `legacy_d1_id` موجود.
