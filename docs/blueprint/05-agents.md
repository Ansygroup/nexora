# 05 — منظومة الوكلاء (Agents)

الخدمة: `services/agent-runtime` (Python 3.12, FastAPI للصحة والمقاييس فقط + مستهلك Redis Streams). الوكلاء **لا يملكون** أي اتصال بقاعدة البيانات أو أسرار المستخدمين؛ كل شيء عبر **Tool Gateway** في core-api (ADR-006).

## 1. الهرم (Hierarchy) في v1

```mermaid
flowchart TD
  O[Chief Orchestrator] --> BD[Business Director]
  O --> GD[Growth Director]
  O --> CD[Creative Director]
  O --> QD[Quality Director]
  O -.Phase 4.-> RD[Revenue Director]
  O -.Phase 5.-> OD[Operations Director]
  BD --> RS[research-specialist<br/>skill: competitor-research]
  BD -->|skill: business-intelligence| BD
  GD --> SEO[seo-specialist<br/>skill: technical-seo]
  CD -->|skill: website-design| CD
  QD --> QA[qa-specialist<br/>tool: qa.check_site]
```

| Agent | دوره | المهارات/الأدوات في v1 | يقدر ينشئ child لـ |
|---|---|---|---|
| `orchestrator` | يستقبل الحدث، يقرر الخطة، يوزع، يجمع النتيجة، يحترم الميزانية | لا مهارات LLM مباشرة؛ منطق **حتمي** (state machine) في v1 | كل الـ directors |
| `business-director` | فهم النشاط | `business-intelligence` | `research-specialist` |
| `research-specialist` | المنافسون | `competitor-research` | — |
| `growth-director` | النمو | تفويض فقط | `seo-specialist` |
| `seo-specialist` | خطة SEO | `technical-seo` | — |
| `creative-director` | الهوية والموقع | `website-design` | `qa-specialist` (عبر quality) |
| `quality-director` / `qa-specialist` | بوابة الجودة | `qa.check_site` (حتمي: Lighthouse-like checks، روابط، نماذج، تباين، طول meta، RTL) | — |
| `revenue-director`, `operations-director` | stubs | — | — |

> **قرار v1:** الـ orchestrator **ليس LLM** — هو workflow حتمي مكتوب بالكود لكل موضوع حدث. هذا يجعل الـ MVP متوقعاً ورخيصاً وقابلاً للاختبار. تحويله إلى orchestrator مخطط بالنموذج = Phase 5.

### ملف تعريف الوكيل (`agents/<name>/agent.yaml`)
```yaml
name: business-director
version: 1.0.0
role: "Understands the client's business from measured evidence."
skills: ["business-intelligence@^1"]
may_spawn: ["research-specialist"]
default_budget: { max_cost_usd: 0.25, max_tool_calls: 30, timeout_seconds: 180 }
autonomy_level: 1
```

## 2. Workflows الحتمية للـ orchestrator

| الحدث | الخطوات | ينتهي بـ |
|---|---|---|
| `analysis_job.audited` | (1) إذا `suggest_competitors` ولا يوجد منافسون → `research-specialist(competitor-research, mode=suggest)` → النتيجة تُحفظ كـ `competitors.source=suggested` **غير مفعلة** حتى يؤكد العميل. (2) `business-director(business-intelligence)` . (3) إذا يوجد منافسون مقاسون → `research-specialist(competitor-research, mode=explain)`. 2 و3 بالتوازي. | `AgentResult` للـ orchestrator فيه `{insights, business_profile, summary, comparison_explanation}` |
| `plan.requested` | `growth-director` → `seo-specialist(technical-seo)` | plan_items |
| `site_draft.requested` | `creative-director(website-design)` (يبني preview ويشغل QA داخلياً) → `quality-director` يتحقق من `qa_report` نهائياً | site_draft `ready` أو `failed` |

## 3. العقود (JSON Contracts)
- **[AgentTask](schemas/agent-task.schema.json)** — المهمة: `task_id`, `tenant_id`, `correlation_id`, `agent`, `skill`, `skill_version`, `goal`, `input`, `context_refs`, `allowed_tools`, `budget`, `autonomy_level`, `locale`.
- **[AgentResult](schemas/agent-result.schema.json)** — النتيجة: `status`, `output` (يطابق schema المهارة)، `evidence`, `approval_requests`, `child_tasks`, `warnings`, `error`, `usage`.
- **[ToolCall / ToolCallResult](schemas/tool-call.schema.json)**.
- **[BusinessReport](schemas/business-report.schema.json)** — شكل `reports.data`.

قواعد:
1. core-api يتحقق من `input` قبل إنشاء المهمة، ومن `output` قبل حفظ أي بيانات. مخالفة → `schema_violation`، إعادة واحدة مع رسالة الخطأ للنموذج، ثم `failed`.
2. agent-runtime يتحقق محلياً أيضاً (jsonschema) قبل الإرسال لتوفير الوقت.
3. الأنواع تتولد: Rust (`nexora-types` + schemars) هو المصدر → JSON Schemas → Pydantic (datamodel-codegen) وTS (`packages/shared-types`). CI يفشل لو اختلفت.

## 4. Tool Gateway (في core-api: `modules/agents/gateway.rs`)

كل `POST /internal/v1/tool-calls` يمر بهذه الخطوات بالترتيب:
1. **Auth**: token داخلي + `agent_run_id` بحالة `running`.
2. **Allow-list**: `tool ∈ agent_runs.input.allowed_tools` (= `skill.tools ∩ سياسة المستأجر`). غير ذلك → `denied/not_allowed` + audit.
3. **Args validation**: schema لكل أداة.
4. **Budget**: `tool_calls < max_tool_calls` و`cost_so_far < max_cost` و`now < deadline_at`. غير ذلك → `budget_exceeded`.
5. **Tenant scope**: أي `id` في args يُقرأ داخل `TenantTx` للمستأجر → موارد مستأجر آخر = `not_found`.
6. **Execute** (مع timeout لكل أداة).
7. **Record**: `tool_calls` (args digest + preview منقّح، مدة، حالة).

| Tool | ينفذها | الوصف | حدود |
|---|---|---|---|
| `web.fetch_page` | core (`safe-fetch`) | جلب صفحة عامة + `analyze_page` اختياري | SSRF rules، 500KB، 12s، UA `NexoraAudit/1.0`، 3 redirects يتحقق كل واحد |
| `web.fetch_robots_sitemap` | core | robots.txt + sitemap.xml (head) | 100KB |
| `audit.analyze_page` | core (`site-audit`) | تحليل HTML محفوظ | حتمي |
| `audit.compare` | core | مقارنة page_audits | حتمي |
| `data.read` | core | قراءة `project/analysis_job/page_audit/report/plan/site_draft` بالمعرّف | مستأجر الـ run فقط؛ يحذف PII (هواتف/إيميلات) من findings |
| `report.save`, `plan.save`, `site.save_draft` | core | حفظ مخرجات (تحقق schema) | فقط لـ `correlation_id` الخاص بالـ run |
| `site.build_preview` | core → `site-builder` | بناء static export من SiteSpec ورفعه إلى `preview-<id>` | 60s، حجم bundle ≤ 20MB |
| `qa.check_site` | core → chromium | فحص الـ preview (390px و1366px) | 90s |
| `approval.request` | core | إنشاء approval L2 | فقط إذا `autonomy_level=2` |
| `llm.complete` | **agent-runtime محلياً** عبر provider layer، لكن يُسجل في core (`tool_calls` + تكلفة) قبل/بعد | النموذج | الميزانية |

> لا يوجد tool لتنفيذ إجراء L2 أو L3. التنفيذ دائماً من core بعد موافقة إنسان.

## 5. طبقة النماذج (Model-agnostic provider layer)
```
nexora_agents/llm/
  base.py         # class LLMProvider(Protocol): complete(messages, *, json_schema, max_tokens, temperature) -> Completion
  registry.py     # tier -> (provider, model) from env LLM_PROVIDER_SMALL / _STANDARD / _LARGE
  providers/      # one adapter per vendor (openai_compat.py, anthropic.py, google.py, local_vllm.py ...)
  pricing.yaml    # per-model $/1M tokens in/out  -> cost_usd_micros
```
- المهارة تطلب `tier` فقط. تغيير المزود = تغيير env + `pricing.yaml`، بدون لمس المهارات.
- `json_schema` يُمرر للمزود إن دعم structured output، وإلا تعليمات + تحقق + إعادة.
- Fallback: إذا المزود الأساسي رجع 5xx/timeout مرتين → المزود الاحتياطي لنفس الـ tier (إن وُجد).
- **لا تُرسل أسرار** أو PII غير لازمة للنموذج: `data.read` يحذف الهواتف/الإيميلات من findings.

## 6. الميزانيات والتكلفة
| المستوى | الحد الافتراضي (قابل للتعديل بقرار Ansy) |
|---|---|
| مهمة مهارة | `max_cost_usd` من frontmatter المهارة (0.10–0.60$) |
| رحلة MVP كاملة لمشروع (تحليل + خطة + موقع) | ≤ 1.00$ |
| شهرياً لمستأجر الخطة المجانية | 3.00$ — بعدها `budget_exceeded` (402) للعمليات الذكية؛ الفحص الحتمي يستمر |
| فحص مجاني بدون حساب | insights بنموذج `small` فقط، ≤ 0.02$ |

التكلفة تُحسب من `usage` الحقيقي × `pricing.yaml` وتُخزن في `agent_runs.cost_usd_micros`، وتُجمع في Redis `cost:{tenant}:{yyyymm}` للفحص السريع.

## 7. المراقبة (Observability)
- كل run = span (`agent`, `skill`, `skill_version`, `tenant_id`, `correlation_id`)، وكل tool/LLM call = child span.
- Dashboards: نسبة النجاح لكل مهارة/إصدار، p50/p95 مدة، تكلفة لكل مهارة/مستأجر/يوم، `schema_violation` rate، `tool denied` count.
- تنبيهات: نجاح مهارة < 90% خلال ساعة؛ تكلفة يومية > 2× المتوسط؛ DLQ غير فارغ.

## 8. Guardrails
1. **Prompt injection:** محتوى المواقع يدخل النموذج داخل كتلة `<untrusted_page_content>` مع تعليمات صريحة بأنه بيانات. الأدوات المتاحة أصلاً لا تسمح بأفعال خطرة، فأسوأ حالة = نص سيء يُرفض بالـ schema/QA.
2. **No fabrication:** المهارات تُلزم بـ evidence؛ core يرفض insight بدون evidence يشير لـ page_audit موجود في نفس الـ job.
3. **Claims filter:** فلتر حتمي على المخرجات النصية يمنع عبارات الضمان ("نضمن"، "guarantee"، "#1 on Google"، أرقام زيارات) → تحذير وإعادة.
4. **PII:** لا تُكتب بيانات leads في prompts في v1 أصلاً.
5. **Kill switch:** متغير `AGENTS_ENABLED=false` أو لكل مهارة `skills_disabled=[...]` في config → core لا ينشئ مهام، والتقارير تُحفظ حتمية فقط (`partial`).
6. **Timeouts وإلغاء:** deadline في كل مهمة؛ إلغاء job يلغي كل الـ runs بنفس `correlation_id`.

## 9. هيكل كود agent-runtime
```
services/agent-runtime/nexora_agents/
  main.py              # starts consumer loop + FastAPI (/healthz, /metrics)
  consumer.py          # XREADGROUP nexora:events group agent-runtime; dispatch by topic
  orchestrator/
    workflows.py       # analysis_job_audited(), plan_requested(), site_draft_requested()
  agents/              # director/specialist classes (thin: load agent.yaml, run skill)
  skills/
    registry.py        # loads /skills/*/SKILL.md (+schema, evals); resolves skill@^1
    runner.py          # build prompt from SKILL.md body + input; call LLM; validate; retry once
  tools/client.py      # typed client for /internal/v1/tool-calls
  llm/                 # provider layer (above)
  evals/cli.py         # `nexora-agents evals --skill x` runs evals.jsonl against fixtures
```
