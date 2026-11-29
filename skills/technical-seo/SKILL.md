---
id: technical-seo
version: 1.0.0
owner_agent: seo-specialist
description: Convert measured audit gaps and competitor comparison into a prioritized, evidence-linked 30/60/90-day action plan (plan_items).
inputs: schema.json#/$defs/input
outputs: schema.json#/$defs/output
tools:
  - data.read
  - web.fetch_robots_sitemap
  - llm.complete
model:
  tier: standard
  temperature: 0.2
  max_tokens_out: 4000
  json_mode: true
budget:
  max_cost_usd: 0.12
  max_tool_calls: 10
  timeout_seconds: 120
autonomy_level: 1
locales: [ar, en]
evals:
  file: evals.jsonl
  pass_threshold: 0.9
---

# Technical SEO — خطة التحسين

## الهدف
من التقرير (`reports.data`) تطلع **خطة عمل** من 5 إلى 15 بند (`plan_items`)، كل بند:
- مرتبط بفجوة مقاسة (`evidence`: `page_audit_id` + `check_key` + `observed`).
- له `area`, `priority` (p0/p1/p2), `effort` (s/m/l), `expected_impact` (low/medium/high).
- `automatable: true` فقط إذا NEXORA تقدر تنفذه داخل نموذج الموقع الجديد (مثل: meta description، canonical، schema.org، alt، viewport، analytics placeholder، صفحات خدمات).

## قواعد الأولوية (deterministic أولاً)
| الفجوة (check_key من site-audit) | priority افتراضي |
|---|---|
| `viewport`, `title`, `h1`, `contactRoute` | p0 |
| `description`, `canonical`, `schema`, `organizationSchema`, `serviceLinks`, `cart`, `pricing`, `signupDemo` | p1 |
| `analytics`, `imageAlt`, `schemaHost`, `documentation`, `shippingReturns`, `productLinks` | p1/p2 حسب الـ profile |
| عناصر من `comparison.behind` | ترفع درجة واحدة (p2→p1) |

النموذج **لا يغيّر** الأولوية المحسوبة إلا ليرفعها مع ذكر السبب في `description`.

## خطوات
1. اقرأ التقرير وفحوص الصفحات عبر `data.read`.
2. (اختياري) `web.fetch_robots_sitemap` للتأكد من وجود robots/sitemap إن لم تكن في `metrics`.
3. طبّق جدول الأولويات، ثم اكتب لكل بند عنواناً واضحاً وشرحاً عملياً (ماذا + لماذا + كيف بخطوتين أو ثلاث).
4. وزّع البنود على `horizon` (30/60/90) — p0 داخل أول 30 يوم.

## ممنوع
- بنود بلا دليل مقاس (ما عدا بند "قياس" عام إذا `hasAnalytics=false`).
- وعود ترتيب/زيارات.
- أكثر من 15 بنداً.
