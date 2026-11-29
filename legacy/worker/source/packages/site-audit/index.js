/**
 * NEXORA - site-audit package (generalized from the LawFirm Growth engine).
 * URL validation (SSRF-safe) + HTML audit extraction + industry detection +
 * scoring. Everything is measured from the HTML or supplied metrics; missing
 * evidence is null/false, never a guessed value.
 */

/** Conservative public IPv4 allow check, shared by literal and DNS validation. */
export function isPublicIpv4(ip) {
  if(!/^\d{1,3}(?:\.\d{1,3}){3}$/.test(ip))return false;
  const [a,b,c,d]=ip.split('.').map(Number);
  if([a,b,c,d].some(n=>n>255))return false;
  return !(a===0||a===10||a===127||a>=224||a===100&&b>=64&&b<=127||a===169&&b===254||a===172&&b>=16&&b<=31||a===192&&(b===168||b===0||b===2)||a===198&&(b===18||b===19||b===51&&c===100)||a===203&&b===0&&c===113);
}

/** Validate a URL the system may fetch. Blocks SSRF targets and non-HTTP(S). */
export function validateUrl(input) {
  if (typeof input !== 'string' || !input.trim()) return { ok: false, reason: 'empty url' };
  let u;
  try {
    u = new URL(input.trim());
  } catch {
    return { ok: false, reason: 'not a valid URL' };
  }
  if (u.protocol !== 'https:' && u.protocol !== 'http:') {
    return { ok: false, reason: `protocol ${u.protocol} not allowed` };
  }
  if (u.username || u.password) return { ok: false, reason: 'credentials in URL not allowed' };
  const host = u.hostname.toLowerCase().replace(/\.$/, '');
  if (host.includes(':') || host.startsWith('[')) return {ok:false,reason:'IPv6 literal targets are not supported'};
  if (!host.includes('.') || /(?:^|\.)(?:localhost|local|internal|lan|home|test|invalid)$/.test(host)) return {ok:false,reason:'local or special-use hostname not allowed'};
  if (/^\d+\.\d+\.\d+\.\d+$/.test(host) && !isPublicIpv4(host)) return {ok:false,reason:'private/reserved IP not allowed'};
  u.hostname=host;
  if (u.port && u.port !== '443' && u.port !== '80') {
    return { ok: false, reason: `port ${u.port} not allowed` };
  }
  return { ok: true, url: u.toString(), hostname: host };
}

/**
 * Industry packs: keyword sets used to detect the business type and to find
 * service/offering pages. Detection is a keyword heuristic - the report says
 * so and shows the matched terms. 'general' is the honest fallback.
 */
export const INDUSTRY_PACKS = {
  legal: ['lawyer', 'attorney', 'law firm', 'legal', 'immigration', 'divorce', 'personal injury', 'litigation'],
  medical: ['clinic', 'dentist', 'dental', 'doctor', 'medical', 'patient', 'therapy', 'dermatology', 'chiropract'],
  realEstate: ['real estate', 'realtor', 'property', 'homes for sale', 'listing', 'broker', 'mortgage'],
  restaurant: ['restaurant', 'menu', 'cafe', 'catering', 'cuisine', 'reservation', 'dine'],
  ecommerce: ['shop', 'cart', 'checkout', 'products', 'shipping', 'add to cart', 'store'],
  contractor: ['contractor', 'roofing', 'plumbing', 'hvac', 'remodel', 'construction', 'electrician', 'free estimate', 'quote'],
  agency: ['marketing agency', 'our services', 'branding', 'campaigns', 'clients', 'portfolio'],
};

const GENERIC_SERVICE_TERMS = ['خدمات', 'حلول', 'أسعار', 'تواصل', 'services', 'solutions', 'what we do', 'our work', 'products', 'pricing', 'book', 'consultation', 'contact'];
const PHONE_RE = /(?:\+?1[\s.-]?)?(?:\(\d{3}\)\s?|\d{3}[\s.-])\d{3}[\s.-]\d{4}\b/g;
const EMAIL_RE = /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g;

function stripTags(s) {
  return s.replace(/&#(x[0-9a-f]+|[0-9]+);/gi,(_,n)=>{const c=n[0].toLowerCase()==='x'?parseInt(n.slice(1),16):Number(n);return c<=0x10ffff?String.fromCodePoint(c):'';}).replace(/&amp;/g,'&').replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim();
}

function extractAnchors(html) {
  const out = [];
  const re = /<a\b[^>]*?href=["']([^"']*)["'][^>]*>([\s\S]*?)<\/a>/gi;
  let m;
  while ((m = re.exec(html))) out.push({ href: m[1], text: stripTags(m[2]).slice(0, 120) });
  return out;
}

function extractJsonLdTypes(html) {
  const types = new Set();
  const re = /<script[^>]*type=["']application\/ld\+json["'][^>]*>([\s\S]*?)<\/script>/gi;
  let m;
  const walk = (o) => {
    if (Array.isArray(o)) return o.forEach(walk);
    if (o && typeof o === 'object') {
      if (o['@type']) (Array.isArray(o['@type']) ? o['@type'] : [o['@type']]).forEach((x) => types.add(String(x)));
      Object.values(o).forEach(walk);
    }
  };
  while ((m = re.exec(html))) {
    try { walk(JSON.parse(m[1])); } catch { /* malformed block counts as absent */ }
  }
  return [...types].sort();
}

/** Keyword-heuristic industry detection. Returns pack name + the terms that matched. */
export function detectIndustry(html) {
  const text = ' ' + stripTags(html).toLowerCase() + ' ';
  let best = { industry: 'general', matched: [], hits: 0 };
  for (const [name, terms] of Object.entries(INDUSTRY_PACKS)) {
    const matched = terms.filter((t) => text.includes(t));
    if (matched.length > best.hits) best = { industry: name, matched, hits: matched.length };
  }
  if (best.hits < 2) return { industry: 'general', matched: best.matched, confidence: 'low' };
  return { industry: best.industry, matched: best.matched, confidence: best.hits >= 4 ? 'medium' : 'low' };
}

/** Extract measurable findings from an HTML document string. */
export const SITE_PROFILES=['editorial','localService','law','shop','saas','general'];
export const PROFILE_LABELS={editorial:'Blog / editorial',localService:'Local service',law:'Law firm',shop:'Shop',saas:'SaaS',general:'General website'};
export function detectSiteProfile(html) {
  const text=stripTags(html.replace(/<(script|style)\b[\s\S]*?<\/\1>/gi,' ')).toLowerCase();
  const schema=extractJsonLdTypes(html);
  const signals={
    shop:[schema.some(t=>/^(Product|OnlineStore|Store)$/.test(t)),/add to cart|shopping cart|أضف إلى السلة|إضافة إلى السلة|سلة التسوق/.test(text)],
    law:[schema.some(t=>/Attorney|LegalService/.test(t)),/law firm|attorney|مكتب محاماة|مكتب للمحاماة|استشارات قانونية/.test(text)],
    saas:[schema.some(t=>/SoftwareApplication|WebApplication/.test(t)),/start free trial|software as a service|free trial|تجربة مجانية/.test(text)&&/pricing|subscription|software|اشتراك|برمجيات/.test(text)],
    localService:[schema.some(t=>/LocalBusiness|Plumber|Dentist|Physician|Restaurant/.test(t)),/plumbing|roofing|clinic|restaurant|عيادة|سباكة|مطعم|خدمات صيانة/.test(text)],
    editorial:[schema.some(t=>/^(Blog|BlogPosting|NewsArticle|Article)$/.test(t)),(html.match(/href=["'][^"']*\/20\d{2}\/\d{2}\/[^"']+/g)||[]).length>=2]
  };
  for(const profile of ['shop','law','saas','localService','editorial'])if(signals[profile].some(Boolean))return {profile,confidence:signals[profile].every(Boolean)?'medium':'low',evidence:signals[profile].map((v,i)=>v?(i===0?'structured data':'page text / link pattern'):null).filter(Boolean)};
  return {profile:'general',confidence:'low',evidence:['no specialized profile established']};
}
export function editorialLinks(html, base) {
  const out=[];
  for(const a of extractAnchors(html))try{const u=new URL(a.href,base);u.hash='';if(u.origin===new URL(base).origin&&/\/20\d{2}\/\d{2}\/[^/]+/.test(u.pathname)&&!out.includes(u.href))out.push(u.href);}catch{}
  return out.slice(0,2);
}
export function auditHtml(html, opts = {}) {
  if (typeof html !== 'string') throw new TypeError('html must be a string');
  const lower = html.toLowerCase();
  const anchors = extractAnchors(html);
  const title = (html.match(/<title[^>]*>([\s\S]*?)<\/title>/i) || [null, ''])[1].trim();
  const meta = (name) => {
    const m = html.match(new RegExp(`<meta[^>]+(?:name|property)=["']${name}["'][^>]+content=["']([^"']*)["']`, 'i')) ||
      html.match(new RegExp(`<meta[^>]+content=["']([^"']*)["'][^>]+(?:name|property)=["']${name}["']`, 'i'));
    return m ? m[1] : '';
  };
  const h1s = [...html.matchAll(/<h1\b[^>]*>([\s\S]*?)<\/h1>/gi)].map((m) => stripTags(m[1])).filter(Boolean);
  const canonical = (html.match(/<link[^>]+rel=["']canonical["'][^>]+href=["']([^"']+)["']/i) ||
    html.match(/<link[^>]+href=["']([^"']+)["'][^>]+rel=["']canonical["']/i) || [null, ''])[1];
  const imgs = [...html.matchAll(/<img\b[^>]*>/gi)];
  const imgsNoAlt = imgs.filter((t) => {
    const alt = t[0].match(/alt=["']([^"']*)["']/i);
    return !alt || !alt[1].trim();
  }).length;
  const scripts = [...html.matchAll(/<script\b[^>]*src=["']([^"']+)["']/gi)].map((m) => m[1]);
  const thirdParty = [...new Set(scripts.map((s) => (s.match(/^(?:https?:)?\/\/([^/]+)/i) || [])[1]).filter(Boolean))].sort();
  const schemaTypes = extractJsonLdTypes(html);
  const text = stripTags(html.replace(/<(script|style|noscript)\b[\s\S]*?<\/\1>/gi, ' '));
  const words = text ? text.split(/\s+/).filter(Boolean).length : 0;
  const phones = [...new Set(text.match(PHONE_RE) || [])].slice(0, 6);
  const emails = [...new Set((text.match(EMAIL_RE) || []).filter((e) => !/\.(png|jpe?g|gif|webp|svg)$/i.test(e) && !/sentry|wixpress|example\.(com|org)/i.test(e)))].slice(0, 6);

  const industry = opts.industry && INDUSTRY_PACKS[opts.industry]
    ? { industry: opts.industry, matched: INDUSTRY_PACKS[opts.industry], confidence: 'declared' }
    : detectIndustry(html);
  const serviceTerms = industry.industry === 'general' ? GENERIC_SERVICE_TERMS : [...INDUSTRY_PACKS[industry.industry], ...GENERIC_SERVICE_TERMS];

  const serviceLinks = new Set();
  for (const a of anchors) {
    const hay = `${a.href} ${a.text}`.toLowerCase();
    if (a.text && a.text.length <= 70 && serviceTerms.some((k) => hay.includes(k))) {
      serviceLinks.add(a.href.toLowerCase() || a.text.toLowerCase());
    }
  }
  const locationLinks = new Set();
  for (const a of anchors) {
    const h = a.href.toLowerCase();
    if (h.includes('/locations/') || h.includes('/areas-we-serve') || h.includes('/service-area') || h.includes('/branches')) {
      locationLinks.add(h);
    }
  }

  const articleLinks=opts.url?editorialLinks(html,opts.url):[];
  const editorial=articleLinks.length>=2||schemaTypes.some(t=>/^(Blog|BlogPosting|NewsArticle|Article)$/.test(t))||(/مدونة|آخر المقالات|آخر المشاركات|مقالات|blog|latest posts/i.test(text)&&articleLinks.length>0);
  const schemaUrls=[];
  for(const block of html.matchAll(/<script[^>]*type=["']application\/ld\+json["'][^>]*>([\s\S]*?)<\/script>/gi))try{const walk=o=>{if(Array.isArray(o))return o.forEach(walk);if(o&&typeof o==='object'){if(o['@type']==='WebSite'&&typeof o.url==='string')schemaUrls.push(o.url);Object.values(o).forEach(walk);}};walk(JSON.parse(block[1]));}catch{}
  const schemaUrlMismatch=Boolean(canonical&&schemaUrls.some(u=>{try{return new URL(u).hostname!==new URL(canonical).hostname;}catch{return false;}}));
  const detectedProfile=detectSiteProfile(html);
  const profile=SITE_PROFILES.includes(opts.profile)?opts.profile:detectedProfile.profile;
  const hasBusinessSchema = schemaTypes.some((t) => /business|organization|service|store|restaurant|attorney|physician|dentist|realestate/i.test(t));
  const has = (n) => lower.includes(n);
  return {
    commerce:{cart:/add to cart|shopping cart|أضف إلى السلة|إضافة إلى السلة|سلة التسوق/i.test(text),products:anchors.some(a=>/\/products?\/|منتج/i.test(a.href+' '+a.text)),policies:/shipping|returns|refund|الشحن|الاسترجاع|الإرجاع/i.test(text)},
    software:{pricing:/pricing|أسعار|التسعير/i.test(text),signup:anchors.some(a=>/signup|sign-up|register|demo|trial|تسجيل|جرب|تجربة/i.test(a.href+' '+a.text)),docs:anchors.some(a=>/docs|documentation|help|مساعدة|توثيق/i.test(a.href+' '+a.text))},
    profile, profileDetection:{...detectedProfile,selected:opts.profile?'declared':'automatic'}, articleLinks, schemaUrls, schemaUrlMismatch,
    url: opts.url || null,
    title:stripTags(title),
    titleLength: stripTags(title).length,
    metaDescription: meta('description'),
    hasViewport: Boolean(meta('viewport')),
    h1Count: h1s.length,
    h1Text: h1s[0] || '',
    canonical: canonical || '',
    schemaTypes,
    hasBusinessSchema,
    forms: (html.match(/<form\b/gi) || []).length,
    telLinks: anchors.map((a) => a.href).filter((h) => h.toLowerCase().startsWith('tel:')).length,
    mailtoLinks: anchors.map((a) => a.href).filter((h) => h.toLowerCase().startsWith('mailto:')).length,
    images: imgs.length,
    imagesMissingAlt: imgsNoAlt,
    scriptCount: scripts.length,
    thirdPartyDomains: thirdParty,
    hasAnalytics: has('googletagmanager.com') || has('gtag(') || has('google-analytics.com') || has('fbq(') || has('clarity.ms') || has('hotjar'),
    hasBooking: has('calendly') || has('acuityscheduling') || has('booksy') || has('opentable') || has('zocdoc') || has('clio'),
    hasChat: has('intercom') || has('tawk.to') || has('drift.com') || has('livechat') || has('crisp.chat') || has('tidio') || has('whatsapp'),
    hasFaq: /faq|frequently asked|أسئلة شائعة|الأسئلة الشائعة/i.test(text),
    hasBlog: editorial || anchors.some((a) => /\/(blog|news|articles|insights)|مقالات|مدونة|أخبار/i.test(a.href+' '+a.text)),
    wordCount: words,
    servicePageLinks: serviceLinks.size,
    locationPageLinks: locationLinks.size,
    phones,
    emails,
    industry,
  };
}

/**
 * Gap score, 0-100 measured points of weakness (higher = more measured gaps).
 * Site Health for the business report is the complement: healthScore100().
 * The rubric's reputation component (10 pts) is not website-measurable:
 * measured maximum is 90, coveragePct records that.
 */
export function scoreAudit(f, metrics = {}) {
  const profile=SITE_PROFILES.includes(f.profile)?f.profile:'general';
  const checks=[['technical','viewport',Boolean(f.hasViewport),5],['technical','canonical',Boolean(f.canonical),5],['technical','h1',f.h1Count>0,5],['technical','title',Boolean(f.title),5],['metadata','description',Boolean(f.metaDescription),5],['metadata','schema',f.schemaTypes.length>0,5],['metadata','schemaHost',!f.schemaUrlMismatch,5],['measurement','analytics',Boolean(f.hasAnalytics),5]];
  if(f.images>0)checks.push(['imageText','imageAlt',f.imagesMissingAlt===0,10]);
  if(profile==='localService'||profile==='law'){
    checks.push(['servicePages','serviceLinks',f.servicePageLinks>0,5],['conversion','contactRoute',f.forms>0||f.telLinks>0||f.mailtoLinks>0||f.hasChat,5],['metadata','organizationSchema',f.hasBusinessSchema,5]);
  }
  if(profile==='shop')checks.push(['commerce','cart',f.commerce.cart,5],['commerce','productLinks',f.commerce.products,5],['commerce','shippingReturns',f.commerce.policies,5]);
  if(profile==='saas')checks.push(['software','pricing',f.software.pricing,5],['software','signupDemo',f.software.signup,5],['software','documentation',f.software.docs,5]);
  const parts={};let max=0;const applicableChecks=[];
  for(const [area,key,pass,weight]of checks){max+=weight;const gap=pass?0:weight;parts[area]=(parts[area]||0)+gap;applicableChecks.push({key,pass,weight});}
  if(f.images>0){parts.imageText=Math.round(f.imagesMissingAlt/f.images*10);}
  const gap=Object.values(parts).reduce((a,b)=>a+b,0),health=Math.round((max-gap)/max*100);
  return {profile,parts,applicableChecks,measuredTotal:gap,measuredMax:max,gapScore100:100-health,healthScore100:health,coveragePct:null,grade:gradeFor(health),excluded:['reputation','content quality','rankings','revenue','browser performance','mandatory booking/phone/FAQ','homepage word minimum'],coverageNote:`${PROFILE_LABELS[profile]} technical profile: ${max} applicable points, normalized to 100. Only this profile's checks apply. No reputation, content-quality, ranking, revenue or rendered-speed assessment. Empty alt can be intentional for decorative images.`};
}

export function gradeFor(health) {
  if (health >= 80) return 'A';
  if (health >= 65) return 'B';
  if (health >= 50) return 'C';
  return 'D';
}

export const GRADE_LABELS = { A: 'strong', B: 'good with clear gaps', C: 'needs work', D: 'major measured gaps' };

/** Core comparable checks used in the competitor table. Each is a measured boolean. */
export const CORE_CHECKS = [
  ['viewport', (f) => f.hasViewport, 'mobile viewport'],
  ['metaDescription', (f) => Boolean(f.metaDescription), 'meta description'],
  ['businessSchema', (f) => f.hasBusinessSchema, 'business structured data'],
  ['h1', (f) => f.h1Count > 0, 'H1 heading'],
  ['form', (f) => f.forms > 0, 'inquiry form'],
  ['clickToCall', (f) => f.telLinks > 0, 'click-to-call'],
  ['booking', (f) => f.hasBooking, 'online booking'],
  ['chat', (f) => f.hasChat, 'chat/messaging'],
  ['faq', (f) => f.hasFaq, 'FAQ content'],
  ['blog', (f) => f.hasBlog, 'blog/resources'],
  ['analytics', (f) => f.hasAnalytics, 'analytics tag'],
  ['servicePages', (f) => f.servicePageLinks > 0, 'service pages linked'],
];

/** Compare the main site against competitor audits on the core checks. Measured only. */
export function compareWithCompetitors(mainFindings, competitorFindings) {
  const checks=scoreAudit(mainFindings).applicableChecks;
  const labels={viewport:'Mobile viewport',canonical:'Canonical URL',h1:'H1 heading',title:'Page title',description:'Meta description',schema:'Structured data',schemaHost:'Schema/canonical host consistency',analytics:'Analytics tag',imageAlt:'Image alt review',serviceLinks:'Service links',contactRoute:'Contact route',organizationSchema:'Organization schema',cart:'Cart action',productLinks:'Product links',shippingReturns:'Shipping/returns text',pricing:'Pricing text',signupDemo:'Signup/trial/demo',documentation:'Help/documentation'};
  const rows=checks.map(c=>({key:c.key,label:labels[c.key]||c.key,main:c.pass,competitors:competitorFindings.map(f=>f.profile!==mainFindings.profile?null:(scoreAudit(f).applicableChecks.find(x=>x.key===c.key)?.pass??null))}));
  const gapsWhereBehind = rows.filter((r) => !r.main && r.competitors.some(Boolean)).map((r) => r.label);
  const gapsWhereAhead = rows.filter((r) => r.main && r.competitors.some((c) => c===false)).map((r) => r.label);
  return { rows, behind: gapsWhereBehind, ahead: gapsWhereAhead };
}

/** Short, factual issue list from findings + metrics. Each item cites a measurement. */
export function topIssues(f, metrics = {}) {
  const out=[];
  if(!f.hasViewport)out.push('no mobile viewport meta tag');
  if(!f.title)out.push('missing page title');
  if(!f.metaDescription)out.push('missing meta description');
  if(!f.h1Count)out.push('no H1 heading');
  if(!f.canonical)out.push('missing canonical URL');
  if(!f.schemaTypes.length)out.push('no structured data detected');
  if(f.schemaUrlMismatch)out.push('WebSite schema URL host differs from canonical host');
  if(!f.hasAnalytics)out.push('no analytics tag detected');
  if(f.imagesMissingAlt)out.push(`${f.imagesMissingAlt} images have empty or missing alt; review decorative intent`);
  if(['law','localService'].includes(f.profile)){
    if(!f.servicePageLinks)out.push('no dedicated service pages linked');
    if(!(f.forms||f.telLinks||f.mailtoLinks||f.hasChat))out.push('no contact route detected');
    if(!f.hasBusinessSchema)out.push('no business structured data (schema.org)');
  }
  if(f.profile==='shop'){if(!f.commerce.cart)out.push('no cart action detected');if(!f.commerce.products)out.push('no product links detected');if(!f.commerce.policies)out.push('no shipping or returns text detected');}
  if(f.profile==='saas'){if(!f.software.pricing)out.push('no pricing text detected');if(!f.software.signup)out.push('no signup, trial or demo link detected');if(!f.software.docs)out.push('no documentation or help link detected');}
  return out;
}
