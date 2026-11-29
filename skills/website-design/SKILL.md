---
id: website-design
version: 1.0.0
owner_agent: creative-director
description: Produce a BrandKit and a SiteSpec (pages, sections, bilingual copy, SEO meta) for the prototype site, applying all automatable plan items.
inputs: schema.json#/$defs/input
outputs: schema.json#/$defs/output
tools:
  - data.read
  - llm.complete
  - site.save_draft
  - site.build_preview
  - qa.check_site
model:
  tier: large
  temperature: 0.5
  max_tokens_out: 12000
  json_mode: true
budget:
  max_cost_usd: 0.60
  max_tool_calls: 15
  timeout_seconds: 300
autonomy_level: 1
locales: [ar, en]
evals:
  file: evals.jsonl
  pass_threshold: 0.9
---

# Website Design — الهوية والنموذج الأولي للموقع

## الهدف
تنتج **نموذج موقع أولي** (prototype) جاهز للمعاينة، **وليس للنشر**. النشر عملية Level 2 تحتاج موافقة العميل في Approval Center.

## المخرجات (مختصر)
1. **BrandKit**: اسم العلامة كما هو (لا تغيّر الاسم)، `palette` (primary/secondary/accent/neutral بصيغة hex مع تحقق تباين WCAG AA ≥ 4.5 للنص)، `typography` من قائمة خطوط مسموحة تدعم العربي (`IBM Plex Sans Arabic`, `Noto Kufi Arabic`, `Tajawal`, `Cairo`, `Inter`)، `tone` (3 صفات)، `logo_text` (شعار نصي فقط في MVP — لا توليد صور شعارات).
2. **SiteSpec**: صفحات من قائمة القوالب المسموحة فقط:
   `home`, `services`, `service_detail`, `about`, `contact`, `faq`, `blog_index` — بحد أقصى 8 صفحات.
   كل صفحة: `slug`, `template`, `sections[]` (من مكتبة الأقسام: `hero`, `features`, `services_grid`, `testimonials_placeholder`, `faq`, `cta`, `contact_form`, `map_placeholder`, `text`), `copy` بالعربي والإنجليزي، `seo` (title ≤ 60 حرف، description ≤ 160، `schema_org` JSON-LD).
3. نموذج تواصل **إلزامي** في `contact` (يرسل إلى `POST /v1/public/leads` عبر `site_key` — يُحقن وقت البناء، لا تكتبه).

## الخطوات
1. اقرأ: المشروع، التقرير (business_profile, insights)، والخطة (plan_items حيث `automatable=true`).
2. صمّم BrandKit؛ إذا الموقع الحالي له ألوان واضحة (من `findings` لاحقاً) حافظ على قربها.
3. اكتب SiteSpec وطبّق كل plan_item قابل للأتمتة (مثلاً: `schema` → JSON-LD `LocalBusiness`؛ `serviceLinks` → صفحات `service_detail`).
4. `site.save_draft` ثم `site.build_preview` (يبني Next.js static export من القوالب) ثم `qa.check_site`.
5. إذا QA فشل في بند قابل للإصلاح (عنوان طويل، تباين ضعيف، رابط مكسور) → أصلح وأعد مرة واحدة. غير ذلك أعد `warnings`.

## ممنوع
- محتوى مختلق عن العميل: شهادات عملاء، أرقام إنجازات، جوائز، أسعار. استخدم placeholders واضحة (`testimonials_placeholder`).
- صور من الإنترنت بدون ترخيص؛ MVP يستخدم أشكال/أيقونات مكتبة التصميم فقط.
- طلب نشر أو أي إجراء Level 2 (هذه المهارة autonomy_level 1).
- HTML/JS حر — فقط قوالب وأقسام من المكتبة (يمنع XSS ويضمن RTL صحيح).
