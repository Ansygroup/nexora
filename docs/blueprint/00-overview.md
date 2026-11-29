# 00 — نظرة عامة، النطاق، والقرارات (Overview & ADRs)

## 1. الهدف من v1
نبني **أول رحلة كاملة** تثبت أن NEXORA تشتغل: العميل يعطي **رابط واحد** ويطلع بـ: تقرير مقاس + خطة + نموذج هوية وموقع + نشر بعد موافقته + نموذج تواصل يجمع العملاء المحتملين في لوحة واحدة.

## 2. حدود الـ MVP (In scope)
1. التسجيل والدخول، مستأجر واحد لكل حساب (مع دعم memberships في البيانات)، أدوار owner/admin/member/viewer.
2. فحص مجاني بدون حساب (`/public/scans`) مثل NEXORA الحالية، وإمكانية "حفظه" في حساب (`claim`).
3. مشروع من رابط → `analysis_job` → فحص الموقع + حتى 3 منافسين → `report` (JSON + HTML + PDF، عربي/إنجليزي).
4. خطة عمل من التقرير (`technical-seo` skill) → قبول الخطة.
5. هوية + نموذج موقع (`website-design` skill) → معاينة على رابط preview.
6. Approval Center: طلب نشر → موافقة صاحب الحساب → نشر على subdomain تابع لـ NEXORA → إمكانية التراجع.
7. نموذج تواصل في الموقع المنشور → `leads` → قائمة leads بسيطة مع حالة ومتابعة.
8. مراقبة أسبوعية + تنبيهات داخل التطبيق (منقولة من NEXORA الحالية) + إيميل عند الإعداد.
9. Audit log لكل إجراء مهم، مراقبة تكلفة كل وكيل.

## 3. خارج النطاق (Non-goals لـ v1)
- بوابة الوكالات الكاملة (agency portal) — نموذج البيانات جاهز (`tenant_links`) لكن بدون واجهة.
- الدومينات المخصصة للعملاء (custom domains) — بعد MVP.
- الفوترة والاشتراكات (Billing) — حقل `tenants.plan` موجود، الدفع لاحقاً (قرار مفتوح).
- حملات إعلانية، إرسال حملات إيميل/واتساب، نشر محتوى تلقائي (موجودة كأسماء actions في Approval Center فقط).
- n8n في مسار الإنتاج — يُشغَّل في docker-compose للتجارب فقط في Phase 0/1 (ADR-009).
- Microservices، Kubernetes، pgvector.
- توليد صور/شعارات بالذكاء الاصطناعي.
- محرر مواقع drag-and-drop (Website Studio الكامل) — v1 يعدّل عبر "أعد التوليد مع ملاحظات".

## 4. مبادئ ثابتة (موروثة من NEXORA الحالية ومعتمدة)
- **Measured, never guessed:** الدرجات والأحكام التقنية تأتي من كود حتمي (site-audit)، والنموذج يشرح ولا يخترع أرقاماً.
- **Supervised autonomy:** نفس مستويات الإجراءات الموجودة حالياً في الكود الحي:
  - L1 تلقائي: تحليل، تقارير، مسودات، معاينات.
  - L2 يحتاج موافقة: `publish_site`, `send_campaign`, `publish_content`, `change_brand`, `launch_ads`, `edit_production`.
  - L3 ممنوع على الوكلاء تماماً: `spend_money`, `refund_payment`, `delete_customer_data`, `transfer_domain`, `change_security_settings`.
- **SSRF-safe fetching:** نفس قواعد `validateUrl` و`resolvePublicHost` (http/https فقط، منافذ 80/443، لا IP خاص، لا IPv6 literal، DNS عام فقط) + حد 500KB و12 ثانية.
- **حدود الاستخدام:** 10 فحوص/ساعة لكل IP بدون حساب، 50/ساعة لكل مستأجر، 10 محاولات دخول/15 دقيقة لكل IP، 20 تعديل مراقبة/ساعة، 10 مواقع مراقبة لكل حساب، 3 منافسين كحد أقصى.

## 5. سجل القرارات المعمارية (ADRs)

| ADR | القرار | السبب | البديل المرفوض |
|---|---|---|---|
| ADR-001 | **Modular monolith** في Rust (`core-api`) + خدمة Python واحدة (`agent-runtime`) | أقل تعقيد تشغيلي، حدود modules واضحة تسمح بالفصل لاحقاً | Microservices من البداية |
| ADR-002 | **PostgreSQL RLS** للعزل بين المستأجرين، مع `SET LOCAL app.tenant_id` في كل transaction | العزل يُفرض في قاعدة البيانات حتى لو أخطأ الكود | فلترة `WHERE tenant_id` في الكود فقط؛ قاعدة لكل مستأجر |
| ADR-003 | **Transactional outbox → Redis Streams** للأحداث | لا نفقد أحداث، ولا نحتاج Kafka | نشر مباشر لـ Redis (يفقد أحداث عند الفشل)؛ Kafka/NATS (ثقيل) |
| ADR-004 | **Opaque session tokens** (sha256 مخزن) + cookie httpOnly للويب، **argon2id** لكلمات المرور | نفس نموذج NEXORA الحالية، إلغاء فوري للجلسات، بدون JWT | JWT؛ مزود خارجي (Auth0/Clerk) — تكلفة واعتماد |
| ADR-005 | **site-audit يُنقل إلى Rust** (`crates/site-audit`) مع **اختبارات تطابق** (golden fixtures) ضد حزمة JS الحالية | الحسابات الحتمية في المحرك الأساسي، سريعة، قابلة للاختبار | تشغيل JS داخل Rust؛ إعادة كتابتها بالنموذج |
| ADR-006 | الوكلاء **ما يلمسون قاعدة البيانات أبداً**؛ كل شيء عبر **Tool Gateway** في core-api | أمان، صلاحيات، ميزانيات، تدقيق في مكان واحد | وصول Python مباشر لـ Postgres |
| ADR-007 | **Model-agnostic provider layer** في Python بـ tiers (`small/standard/large`) | تغيير المزود بدون تغيير المهارات | ربط المهارات باسم نموذج معين |
| ADR-008 | المواقع المولدة = **قوالب Next.js محددة + SiteSpec JSON → static export** تُرفع إلى S3-compatible (Cloudflare R2) وتُخدم عبر Worker صغير `site-host` | آمن (لا HTML حر)، رخيص، سريع، Ansy يستخدم Cloudflare أصلاً | توليد HTML حر بالنموذج؛ استضافة SSR لكل عميل |
| ADR-009 | **n8n ليس في المسار الحرج** في v1؛ يدخل Phase 5 كـ "Automation Engine" يستدعي core-api عبر API key محدود | يقلل نقاط الفشل في الـ MVP | بناء الـ MVP فوق n8n |
| ADR-010 | **UUIDv7** للمعرفات، تُولد في التطبيق | ترتيب زمني، فهارس أفضل، آمنة للعرض | معرفات نصية بالبادئة مثل الحالية `scan_xxx` |
| ADR-011 | **OpenAPI هو العقد**؛ الـ TS client يتولد منه (`packages/api-client`)، وRust يتحقق منه في CI (`utoipa` يولّد spec ويُقارن) | واجهة وخلفية ما يختلفون | عقود يدوية |
| ADR-012 | **i18n: العربي أولاً (RTL)** في الواجهة والتقارير والمواقع المولدة؛ الإنجليزي ثانياً | السوق المستهدف والهوية الحالية لـ NEXORA | — |

## 6. ربط NEXORA الحالية بالتصميم الجديد

### 6.1 الميزات
| الحي اليوم (Worker v13) | في التصميم الجديد | إعادة استخدام |
|---|---|---|
| `POST /api/scans` (فحص + منافسين + تقرير) | `POST /v1/projects` + `analysis_jobs` (async) + `POST /v1/public/scans` | منطق `packages/site-audit` كاملاً (ينقل إلى Rust بنفس النتائج) |
| `validateUrl`, `isPublicIpv4`, `resolvePublicHost`, `fetchPage` | `crates/safe-fetch` في core-api (Tool `web.fetch_page`) | نفس القواعد حرفياً + اختبارات |
| `auditHtml`, `scoreAudit`, `topIssues`, `compareWithCompetitors`, `detectSiteProfile`, `detectIndustry` | `crates/site-audit` | نفس الأوزان والـ profiles (`rubric_version = site-audit@1.0.0`) |
| `packages/report` (HTML + PDF عربي مع reshaper/bidi) | `services/core-api` report renderer: HTML بقالب (askama) + PDF عبر Chromium headless في worker | النصوص والتسميات (`labels.js`) تنقل إلى ملفات i18n؛ تصميم التقرير يُعاد استخدامه |
| حسابات PBKDF2 + جلسات bearer | `auth` module: argon2id + جلسات opaque | **ترحيل المستخدمين** مع التحقق من PBKDF2 القديم ثم إعادة التشفير |
| reset password (يحتاج binding EMAIL غير مفعّل حالياً) | `auth` + `notifications` module عبر مزود إيميل (Resend/SES — قرار مفتوح) | — |
| مراقبة أسبوعية (cron الاثنين 06:00 UTC) + `diffScans` | `monitors` + scheduler داخل core-api + نفس منطق الفرق | `diffScans` ينقل إلى `crates/site-audit::diff` |
| تنبيهات داخل التطبيق | `alerts` | نفس الأنواع + أنواع جديدة |
| `POST /api/actions` (تسجيل موافقة فقط، القرار معطل) | Approval Center كامل (`approvals` + decision + digest + تنفيذ) | قوائم الإجراءات L2/L3 نفسها |
| `agent_runs` (سجل بسيط) | `agent_runs` + `tool_calls` + تكلفة/tokens | — |
| rate limits في D1 | Redis (sliding window) | نفس الأرقام |
| صفحات `/` و`/dashboard` مضمنة في Worker | `apps/web` (Next.js) | النصوص التسويقية العربية |

### 6.2 الجداول (D1 → PostgreSQL)
| D1 | PostgreSQL | ملاحظات |
|---|---|---|
| `tenants` | `tenants` | `legacy_d1_id` للربط؛ `slug` يتولد من الاسم |
| `users` (فيه tenant_id, role) | `users` + `memberships` | المستخدم عام، الدور في `memberships`؛ `password_hash/salt` → `legacy_pbkdf2_*` |
| `sessions` | `sessions` | **لا تُنقل** — المستخدمون يسجلون دخول من جديد |
| `password_resets` | `password_resets` | لا تُنقل |
| `businesses` | `projects` | |
| `scans` | `analysis_jobs` | `report_key` → `share_key_hash` (sha256 للمفتاح القديم حتى تبقى الروابط القديمة شغالة) |
| `audits` | `page_audits` | `metrics_json/findings_json/issues_json` → jsonb |
| `reports` | `reports` | `report_json` → `data` بعد تحويل المفاتيح (snake_case)؛ `html` القديم يُرفع لـ S3 كـ `html_object_key` |
| `monitors` (url + competitor_urls) | `monitors` + `competitors` | المراقبة صارت على مستوى المشروع؛ ننشئ مشروع لكل url مراقب |
| `alerts` | `alerts` | |
| `approvals` | `approvals` | السجلات القديمة pending بدون subject → تُنقل كـ `cancelled` مع ملاحظة |
| `agent_runs` | `agent_runs` | `skill` `business-intelligence@1.0.0` يُقسم إلى `skill` + `skill_version` |
| `rate_limits` | Redis | لا تُنقل |

### 6.3 خطة الانتقال (Migration path)
1. **الآن → نهاية Phase 1:** Worker الحي `nexora` على `nexora.ivo.us.ci` **يبقى شغال بدون تغيير**. (اختياري سريع: تفعيل binding `EMAIL` عشان reset/alerts تشتغل — خارج هذا الـ blueprint.)
2. **Phase 0:** المنصة الجديدة تُبنى على `app.<domain>` / `api.<domain>` (staging). لا مستخدمين حقيقيين.
3. **Phase 1 (الأسبوع الأخير):** سكربت `tools/migrate_d1.py` يقرأ export من D1 (`wrangler d1 export nexora`) ويكتب إلى Postgres (idempotent عبر `legacy_d1_id`). تشغيل تجريبي على staging + مقارنة أعداد.
4. **Cutover:** تجميد الكتابة في الـ Worker (وضع read-only: 503 على POST مع رسالة)، تشغيل الترحيل النهائي، ثم تحويل `nexora.ivo.us.ci` إلى الواجهة الجديدة. الـ Worker يبقى يخدم **روابط التقارير القديمة** `/api/scans/{id}/report.html?k=` عبر redirect إلى `/v1/public/reports/...` لمدة 6 أشهر.
5. **Rollback:** لو فشل الـ cutover، نعيد ربط الدومين بالـ Worker (لم يُحذف شيء) — زمن التراجع دقائق.
6. بعد 30 يوم مستقر: أرشفة D1 (export محفوظ) وحذف الـ Worker بقرار من Ansy.

## 7. أسئلة مفتوحة تحتاج قرار Ansy
1. **الدومين الرسمي** للمنصة والمواقع المنشورة (حالياً `nexora.ivo.us.ci`). مقترح: `app.<domain>`، `api.<domain>`، والمواقع على `<slug>.<sites-domain>`.
2. **مكان الاستضافة** للـ core-api و agent-runtime و Postgres و Redis. مقترح MVP: VPS واحد (Hetzner/DigitalOcean) بـ docker compose + Postgres مُدار (Neon أو Supabase) + Upstash Redis — أو كل شيء على VPS لتقليل التكلفة.
3. **مزود نماذج الذكاء الاصطناعي** الافتراضي لكل tier (الكود مستقل عن المزود).
4. **مزود الإيميل** (Resend / Amazon SES / Cloudflare Email).
5. **الفوترة:** هل الـ MVP مجاني بالكامل (مع حدود) أم نضيف Stripe قبل الإطلاق؟
6. **حد التكلفة لكل عميل** في رحلة MVP (المقترح في 05: ≤ 1.00$ للرحلة الكاملة).
7. هل نحافظ على **الفحص المجاني بدون حساب** كما هو اليوم؟ (المقترح: نعم، مع Turnstile.)
