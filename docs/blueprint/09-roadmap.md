# 09 — خارطة التنفيذ (Roadmap & Tickets)

التذاكر مرقمة `NX-xxx`، كل تذكرة = PR واحد تقريباً، معها معايير قبول قابلة للتحقق. التقدير بأيام تطوير مثالية لمطور واحد متمرس (**تقدير تقريبي** وليس التزاماً).

## Phase 0 — Foundation (≈ 4–5 أسابيع لمطور واحد)

| ID | التذكرة | يعتمد على | تقدير | معايير القبول |
|---|---|---|---|---|
| NX-001 | تهيئة الـ monorepo: Cargo workspace، pnpm+turbo، uv، Makefile، `rust-toolchain.toml`، نقل الكود الحي إلى `legacy/worker/` | — | 1 | `make lint test` يشتغل على مستودع فاضي؛ `legacy/worker/src/index.js` بنفس sha256 للنسخة المنشورة |
| NX-002 | docker-compose محلي (postgres, redis, minio, mailpit, chromium) + `initdb/00_roles.sql` للأدوار الأربعة | NX-001 | 1 | `make dev` يرفع كل الخدمات؛ الأدوار موجودة؛ `nexora_app` NOBYPASSRLS |
| NX-003 | CI أساسي: rust, python, web, security (gitleaks, audits) | NX-001 | 1 | PR تجريبي بسر وهمي يفشل gitleaks؛ PR نظيف أخضر |
| NX-004 | core-api skeleton: config، tracing/OTel، `/healthz` `/readyz`، error type → problem+json، request id، body limit | NX-001 | 2 | `/readyz` = 503 بدون DB؛ أي panic → 500 بدون تفاصيل؛ اختبار شكل Problem |
| NX-005 | Migration `0001_init.sql` = `04-database.sql` + `TenantTx` extractor | NX-002, NX-004 | 2 | `sqlx migrate run` ينجح؛ اختبار SEC-01 وSEC-02 أخضر لكل الجداول |
| NX-006 | Auth: signup/login/logout/me، argon2id، جلسات opaque، cookie + CSRF، bearer | NX-005 | 3 | SEC-06 أخضر؛ token لا يُخزن إلا sha256؛ 30 يوم sliding |
| NX-007 | ترحيل كلمات PBKDF2 القديمة عند الدخول | NX-006 | 0.5 | SEC-07 أخضر بـ fixture بنفس خوارزمية الحي (100k, SHA-256, 32 bytes) |
| NX-008 | Password reset + notifications module (مزود إيميل adapter + mailpit محلياً) | NX-006 | 1.5 | reset ذري، يلغي الجلسات، نفس الرد لبريد غير موجود؛ الإيميل يظهر في mailpit |
| NX-009 | Tenancy: tenants, memberships, active tenant switch, RBAC policy table | NX-006 | 2 | SEC-04 (مصفوفة كاملة) أخضر |
| NX-010 | Audit log module + أحداث auth/tenant | NX-005 | 1 | trigger يمنع التعديل؛ كل إجراء في 02 §6 (الموجود حتى الآن) يكتب صفاً |
| NX-011 | Outbox + relay + Redis Streams + consumer framework + processed_events + DLQ | NX-005 | 3 | AUTO-01، AUTO-02، AUTO-03 خضر؛ metric `outbox_lag_seconds` |
| NX-012 | Rate limiting (Redis) بنفس أرقام الحي + headers | NX-004 | 1 | 11 محاولة دخول → 429 مع Retry-After |
| NX-013 | Approval Center (بدون منفذين بعد): request، list، get، decision مع digest وreauth، expiry scheduler | NX-009, NX-010, NX-011 | 3 | SEC-08 أخضر (ما عدا جزء النشر)؛ approval منتهي بعد 7 أيام |
| NX-014 | agent-runtime skeleton: consumer، skill registry يقرأ `skills/*/SKILL.md`، provider layer (fake + مزود حقيقي واحد)، internal API client؛ نسخ المهارات الأربع و`schemas/` | NX-011 | 3 | يقرأ المهارات الأربع ويتحقق من frontmatter وschemas؛ fake provider يمرر workflow تجريبي |
| NX-015 | Tool Gateway + `agent_runs`/`tool_calls` + budgets + internal API (`/internal/v1/*`) | NX-013, NX-014 | 3 | SEC-09 أخضر؛ كل tool call مسجل؛ تجاوز الميزانية يوقف الـ run |
| NX-016 | `apps/web` skeleton: Next.js، next-intl (ar RTL افتراضي، en)، design-system tokens، صفحات signup/login/dashboard فارغة، api-client مولد | NX-006 | 3 | E2E: تسجيل → دخول → لوحة فارغة بالعربي RTL؛ لقطات 390/1366 بدون تمدد |
| NX-017 | OpenAPI: utoipa + `make gen` + CI diff مع `docs/blueprint/openapi.yaml` | NX-004 | 1 | تغيير endpoint بدون تحديث الملف يفشل CI |
| NX-018 | Deploy pipeline: Dockerfiles، GHCR، staging تلقائي، production بموافقة يدوية، migrations قبل الإقلاع | NX-003 | 2 | نشر staging من tag؛ rollback للـ image السابقة مجرب |

**مخرج Phase 0:** منصة فاضية آمنة: حسابات، عزل مُختبر، أحداث، موافقات، وكلاء يقدرون يشتغلون عبر بوابة الأدوات، واجهة عربية — على staging.

## Phase 1 — Business Intelligence (≈ 4 أسابيع)

| ID | التذكرة | يعتمد على | تقدير | معايير القبول |
|---|---|---|---|---|
| NX-101 | `crates/safe-fetch`: نقل `validateUrl`, `isPublicIpv4`, `resolvePublicHost`, `fetchPage` (حدود 500KB/12s، redirects يتحقق كل واحد، الاتصال بالـ IP المتحقق منه) | NX-001 | 3 | SEC-05 كامل أخضر |
| NX-102 | Fixtures: ≥ 40 HTML + سكربت يولد مخرجات الحي (`legacy` JS) كـ golden JSON | NX-001 | 2 | `tests/fixtures/html` + `tests/parity/golden/*.json` |
| NX-103 | `crates/site-audit`: نقل `auditHtml`, `detectIndustry`, `detectSiteProfile`, `scoreAudit`, `topIssues`, `compareWithCompetitors`, `diffScans` | NX-102 | 5 | Parity (SEO-05) 100% تطابق في score/grade/issues/checks؛ `rubric_version = site-audit@1.0.0` |
| NX-104 | Projects + competitors API | NX-009 | 1.5 | حد 3 منافسين؛ دومين مكرر في نفس المستأجر → 409؛ SEC-03 للمسارات الجديدة |
| NX-105 | Analysis pipeline الحتمي: jobs، consumer `analysis_job.requested`، page_audits، progress، SSE | NX-011, NX-101, NX-103, NX-104 | 4 | تحليل موقع fixture ينتهي `succeeded` بتقرير حتمي حتى مع `AGENTS_ENABLED=false` (`partial`)؛ PERF-02 مبدئي |
| NX-106 | Orchestrator workflow `analysis_job.audited` + مهارتي `business-intelligence` و`competitor-research` | NX-015, NX-105 | 4 | evals ≥ 0.9 للمهارتين؛ AG-03, AG-04, AG-05 خضر؛ partial عند فشل النموذج |
| NX-107 | Reports: بناء `reports.data` + تحقق schema + HTML (قالب عربي/إنجليزي مأخوذ من `packages/report`) + PDF عبر chromium + share links | NX-106 | 4 | التقرير العربي RTL صحيح في HTML وPDF؛ رابط المشاركة يعمل وإلغاؤه يعطي 404 |
| NX-108 | Public scans: `/public/scans`، المستأجر `public`، share key، Turnstile، 10/h/IP، claim | NX-105, NX-107 | 2 | فحص بدون حساب يعرض التقرير؛ claim ينشئ مشروعاً في مستأجر المستخدم |
| NX-109 | Monitoring: monitors، scheduler (SKIP LOCKED)، diff، alerts، إيميل | NX-105, NX-008 | 2.5 | AUTO-06 أخضر؛ تغيير في fixture → alert `change`؛ حد 10 مراقبات |
| NX-110 | Web: صفحة الهبوط (حقل الرابط)، شاشة التقدم، صفحة التقرير، قائمة المشاريع، التنبيهات | NX-016, NX-107, NX-108 | 5 | E2E: رابط → تقرير خلال < 90s على fixture؛ لقطات RTL بدون تمدد؛ Lighthouse ≥ 85 |
| NX-111 | ترحيل D1 (`database/migrate_d1`) + تشغيل تجريبي على staging | NX-104..NX-109 | 2.5 | أعداد مطابقة؛ 20 رابط تقرير قديم تفتح عبر redirect بنفس الدرجة؛ إعادة التشغيل idempotent |
| NX-112 | Cost & observability dashboards للوكلاء | NX-106 | 1 | لوحة بتكلفة لكل مهارة/مستأجر/يوم ونسبة نجاح |

**مخرج Phase 1:** نسخة جديدة تغطي كل ما يفعله Worker الحي اليوم (فحص، منافسين، تقرير HTML/PDF، حسابات، مراقبة) + insights ذكية + بنية جاهزة للوكلاء — ومعها خطة cutover (00 §6.3).

## إكمال رحلة الـ MVP (بعد Phase 1، أجزاء من Phases 2–4) — تذاكر على مستوى أعلى
| ID | التذكرة | معايير القبول المختصرة |
|---|---|---|
| NX-201 | Plans: `technical-seo` + API + تبويب الخطة | evals ≥ 0.9؛ p0 للفجوات الحرجة؛ قبول الخطة |
| NX-202 | `packages/site-templates` (7 قوالب × 9 أقسام، RTL/LTR) + `crates/site-builder` | SITE-01..07 خضر للقوالب |
| NX-203 | `website-design` + preview build + `qa.check_site` | evals ≥ 0.9؛ preview noindex؛ qa_report محفوظ |
| NX-204 | Publishing executor + R2 + `services/site-host` Worker + rollback | PUB-01..05 خضر |
| NX-205 | Leads: `/public/leads`، قائمة، ملاحظات، متابعات، إيميل | CRM-01..03، SEC-10 |
| NX-206 | لوحة المشروع الواحدة (`ProjectDetail`) | تعرض كل البطاقات في 07 §6 |
| NX-207 | Release gate + cutover من Worker الحي | 08 §4 كامل أخضر؛ cutover مع rollback مجرب |

## ترتيب العمل المقترح (critical path)
`NX-001 → 002 → 005 → 006 → 009 → 011 → 013 → 014 → 015` (Foundation)
بالتوازي: `NX-101 → 102 → 103` (site-audit port، مستقل عن Foundation — مناسب لمطور ثاني أو وكيل برمجي)
ثم `NX-104 → 105 → 106 → 107 → 108/109 → 110 → 111`.
