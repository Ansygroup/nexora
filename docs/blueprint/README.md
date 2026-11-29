# NEXORA Technical Blueprint v1

> الحالة: **Draft v1 — 2026-11-29**. مبني على المعمارية اللي اعتمدها Ansy (Rust core + Next.js + Python intelligence + PostgreSQL + Redis + n8n) وعلى كود NEXORA الحي الحالي (Cloudflare Worker + D1، الإصدار 13).
> الهدف: فريق تطوير أو وكيل برمجي يقدر ينفذ **Phase 0 + Phase 1 + رحلة MVP** بدون تخمين.

## الملفات

| # | الملف | المحتوى |
|---|---|---|
| 00 | [00-overview.md](00-overview.md) | النطاق، حدود الـ MVP، ما لن نبنيه، قرارات معمارية (ADRs)، ربط NEXORA الحالية بالتصميم الجديد وخطة الانتقال |
| 01 | [01-repo-structure.md](01-repo-structure.md) | شجرة الـ monorepo، الأدوات (cargo workspace, pnpm+turbo, uv)، docker-compose، CI |
| 02 | [02-core-api.md](02-core-api.md) | هيكل Axum، العزل بين الشركات، المصادقة، الصلاحيات، Approval Center، Audit Log، Event Bus، صيغة الأخطاء |
| 03 | [03-api-contracts.md](03-api-contracts.md) + [openapi.yaml](openapi.yaml) | عقود الـ API للـ MVP (44 مساراً، 54 عملية) + API داخلي للوكلاء |
| 04 | [04-database.md](04-database.md) + [04-database.sql](04-database.sql) | مخطط PostgreSQL (26 جدولاً) مع RLS، الـ migrations، ترحيل بيانات D1 |
| 05 | [05-agents.md](05-agents.md) + [schemas/](schemas/) | الوكلاء، عقود JSON للمهام والنتائج، Tool Gateway، طبقة النماذج، التكلفة والمراقبة |
| 06 | [06-skills/](06-skills/README.md) | صيغة ملفات المهارات + 4 مهارات حقيقية للـ MVP مع evals |
| 07 | [07-mvp-flow.md](07-mvp-flow.md) | رحلة "رابط واحد ← نظام أعمال" كاملة بمخططات تسلسل (mermaid) |
| 08 | [08-testing.md](08-testing.md) | خطة الاختبار لكل معيار جودة |
| 09 | [09-roadmap.md](09-roadmap.md) | Phase 0 و Phase 1 مقسمة إلى تذاكر بمعايير قبول |

## التحقق اللي تم على هذه الوثائق
- `04-database.sql` طُبّق فعلياً على **PostgreSQL 16.2** محلي: 26 جدولاً أُنشئت. واختبار RLS نجح: المستأجر A يشوف بياناته بس، والإدخال لمستأجر ثاني انرفض، وبدون `app.tenant_id` ما يرجع ولا صف، و`audit_log` ما يقبل تعديل.
- `openapi.yaml` نجح في التحقق بـ `openapi-spec-validator` (OpenAPI 3.1).
- كل ملفات JSON Schema (8) صالحة كـ Draft 2020-12، وكل مدخلات الـ evals (13 حالة) تطابق schema المهارة.
- سكربت التحقق: [`../../tools/validate_blueprint.py`](../../tools/validate_blueprint.py).

## قاموس الأسماء (Glossary) — نفس الأسماء في كل الملفات
| المفهوم | الجدول | الـ API | الحدث |
|---|---|---|---|
| مستأجر (شركة/وكالة) | `tenants` | `/tenant` | — |
| مشروع (نشاط + موقعه) | `projects` | `/projects` | `project.created` |
| مهمة تحليل | `analysis_jobs` | `/projects/{id}/analysis-jobs`, `/analysis-jobs/{id}` | `analysis_job.requested/audited/completed/failed` |
| فحص صفحة | `page_audits` | داخل `Report.data` | — |
| تقرير | `reports` | `/reports/{id}` | `report.created` |
| خطة | `plans`, `plan_items` | `/reports/{id}/plans`, `/plans/{id}` | `plan.requested`, `plan.ready` |
| نموذج موقع | `site_drafts` | `/projects/{id}/site-drafts`, `/site-drafts/{id}` | `site_draft.requested`, `site_draft.ready` |
| موافقة | `approvals` | `/approvals` | `approval.requested`, `approval.decided` |
| نشر | `publications` | `/site-drafts/{id}/publish`, `/publications/{id}` | `publication.live`, `publication.failed` |
| عميل محتمل | `leads` | `/projects/{id}/leads`, `/public/leads` | `lead.captured` |
| تشغيل وكيل | `agent_runs`, `tool_calls` | داخلي `/internal/v1/...` | `agent_run.finished` |
