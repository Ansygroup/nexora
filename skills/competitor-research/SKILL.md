---
id: competitor-research
version: 1.0.0
owner_agent: research-specialist
description: Suggest up to 3 comparable competitors when the user gave none, and explain the measured comparison table in plain language.
inputs: schema.json#/$defs/input
outputs: schema.json#/$defs/output
tools:
  - data.read
  - web.fetch_page
  - llm.complete
model:
  tier: standard
  temperature: 0.3
  max_tokens_out: 2500
  json_mode: true
budget:
  max_cost_usd: 0.10
  max_tool_calls: 12
  timeout_seconds: 120
autonomy_level: 1
locales: [ar, en]
evals:
  file: evals.jsonl
  pass_threshold: 0.9
---

# Competitor Research — بحث المنافسين

## وضعين (mode)
- **`suggest`**: العميل ما أعطى منافسين. اقترح حتى 3 مواقع منافسة **قابلة للتحقق**:
  1. ابنِ قائمة مرشحين من معرفة النموذج + نوع النشاط + السوق (`market_hint`).
  2. لكل مرشح: `web.fetch_page` على الصفحة الرئيسية (الـ Tool Gateway يطبق حماية SSRF وحدود الحجم/الوقت).
  3. احتفظ فقط بالمرشحين اللي رجعوا HTTP 2xx **و** نفس `site_profile` تقريباً (يرجع من الأداة). ما ثبت → لا يُقترح.
  4. المخرجات `suggestions` تُعرض للعميل للتأكيد قبل أي فحص مقارنة (لا يُضاف منافس تلقائياً إلى `competitors` بدون تأكيد — `source: suggested`).
- **`explain`**: عندك `comparison` (من crate site-audit: `rows`, `behind`, `ahead`). اكتب شرحاً مختصراً:
  - أين العميل **متأخر** (behind) ولماذا يهم.
  - أين **متقدم** (ahead) — نقاط قوة يبني عليها.
  - لا تقارن صفوفاً قيمتها `null` (المنافس من profile مختلف).

## ممنوع
- اقتراح منافس بدون جلب ناجح لموقعه.
- ادعاء حصة سوقية أو زيارات أو ترتيب.
- أكثر من 3 منافسين (نفس حد NEXORA الحالية `MAX_COMPETITORS = 3`).

## المخرجات
`schema.json#/$defs/output`.
