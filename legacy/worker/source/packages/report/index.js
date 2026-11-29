import {AREAS_AR,AREAS_EN,issueText,COVERAGE_AR,COVERAGE_EN,coverageText,PROFILE_AR} from './labels.js';
import reshaper from 'arabic-persian-reshaper';
import bidiFactory from 'bidi-js';
import { FONT_BASE64, FONT_MAP, UNITS } from './font.gen.js';
const bidi = bidiFactory();
/**
 * NEXORA - report package. Standalone HTML report + dependency-free PDF writer.
 * Reports contain measured facts only; the coverage note is always printed.
 */

function escHtml(s) {
  return String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

const COVERAGE_NOTE = 'Health score covers 90 of the rubric\'s 100 points: reputation (10 pts) is not measurable from a website. Every finding is measured from the public site; nothing here is an estimate or a claim about the quality of the business.';

export function buildReportHtml({ business, main, competitors = [], comparison = null, generatedAt = new Date().toISOString(), lang='en', baseUrl='https://nexora.ivo.us.ci/' }) {
  const ar=lang==='ar',t=(en,arabic)=>ar?arabic:en,s=main.score;
  const coverage=coverageText(main.score,lang);
  const area=k=>(ar?AREAS_AR:AREAS_EN)[k]||k;
  return `<!doctype html><html lang="${ar?'ar':'en'}" dir="${ar?'rtl':'ltr'}"><head><meta charset="utf-8"><base href="${escHtml(baseUrl)}"><meta name="viewport" content="width=device-width,initial-scale=1"><title>NEXORA | ${escHtml(business.name)}</title><link rel="stylesheet" href="/assets/tabler.min.css"><link rel="stylesheet" href="/assets/design.css"></head><body><main class="report-page"><header class="topbar"><a href="/" class="wordmark"><span class="brand-symbol">N</span>NEXORA</a><span class="muted">${t('WEBSITE INTELLIGENCE','تقرير الموقع')}</span></header><section class="report-header"><div><div class="eyebrow">${t('Evidence, before action','الدليل، قبل الخطوة التالية')}</div><h1>${escHtml(business.name)}</h1><div class="muted url">${escHtml(business.url)}</div><p class="micro">${t('Generated','تاريخ التقرير')} ${escHtml(generatedAt.slice(0,16).replace('T',' '))} UTC · ${t('Site profile (heuristic)','نوع الموقع (تصنيف تقريبي)')}: ${escHtml(ar?(PROFILE_AR[business.industry]||business.industry):business.industry)}</p></div><span class="status-pill" style="align-self:start">${t('Measured audit','فحص مقاس')}</span></section><section class="card score-summary" style="margin-top:30px"><div class="score-box"><div class="score">${s.healthScore100}<small>/100</small></div><p class="muted" style="margin:12px 0 0">${t('Site health · Grade','صحة الموقع · التقدير')} ${s.grade}</p></div><div><h2 style="font-size:24px">${t('A clear baseline for your next move.','نقطة بداية واضحة لخطوتك التالية.')}</h2><p class="muted" style="margin:0">${t('This score reflects measurable homepage signals. Review the findings below before deciding what to change.','يعكس التقييم إشارات الصفحة الرئيسية القابلة للقياس. راجع الملاحظات قبل أن تحدد ما تريد تغييره.')}</p></div></section><div class="report-grid"><section><div class="section-heading"><h2>${t('Measured findings','الملاحظات المقاسة')}</h2><span class="muted">${main.issues.length}</span></div><div class="card"><ol class="findings-list">${main.issues.map((x,i)=>`<li><span class="finding-num">${String(i+1).padStart(2,'0')}</span><span>${escHtml(issueText(x,lang))}</span></li>`).join('')||`<li>${t('No gaps found in the measured checks.','لم نجد فجوات في المعايير المقاسة.')}</li>`}</ol></div></section><section><div class="section-heading"><h2>${t('Where gaps appear','أين تظهر الفجوات')}</h2></div><div class="card"><p class="micro" style="margin-top:0">${t('Gap points: lower is better.','نقاط الفجوة: الأقل أفضل.')}</p>${Object.entries(s.parts).map(([k,v])=>`<div class="breakdown-row"><span>${area(k)}</span><strong>${v}</strong></div>`).join('')}</div></section></div><div class="section-heading"><h2>${t('What the page tells us','ما تخبرنا به الصفحة')}</h2></div><div class="card"><div class="report-grid">${[[t('Page title','عنوان الصفحة'),main.findings.title],[t('Structured data','البيانات المنظمة'),main.findings.schemaTypes.join(', ')||t('Not found','غير موجودة')],[t('Forms / click-to-call links','نماذج التواصل / روابط الاتصال'),`${main.findings.forms} / ${main.findings.telLinks}`],[t('Homepage words','كلمات الصفحة الرئيسية'),main.findings.wordCount],[t('Service / location links','روابط الخدمات / المواقع'),`${main.findings.servicePageLinks} / ${main.findings.locationPageLinks}`],[t('Response / HTML size','الاستجابة / حجم HTML'),`${(main.metrics.ttfbSeconds??0).toFixed(2)}s / ${Math.round((main.metrics.homepageBytes??0)/1024)} KB`]].map(([label,v])=>`<div class="fact-row"><span>${label}</span><strong dir="auto">${escHtml(v)}</strong></div>`).join('')}</div></div>${competitors.length?`<div class="section-heading"><h2>${t('Competitor comparison','مقارنة المنافسين')}</h2><p class="micro">${t('Different profiles use different rubrics; scores are not directly comparable. N/A means a different profile or an inapplicable check.','تختلف المعايير حسب نوع الموقع؛ لا تقارن درجات الأنواع المختلفة مباشرة. لا ينطبق تعني اختلاف النوع أو المعيار.')}</p></div><div class="card table-wrap"><table><tr><th>${t('Website','الموقع')}</th><th>${t('Health','التقييم')}</th><th>${t('Grade','التقدير')}</th><th>${t('Findings','الملاحظات')}</th></tr>${competitors.map(c=>`<tr><td class="url">${escHtml(c.domain)}</td><td>${c.score.healthScore100}/100</td><td>${c.score.grade}</td><td>${c.issues.length}</td></tr>`).join('')}</table></div>`:''}${comparison&&competitors.length?`<div class="card table-wrap"><table><tr><th>${t('Measured check','المعيار المقاس')}</th><th>${t('Your site','موقعك')}</th>${competitors.map(c=>`<th class="url">${escHtml(c.domain)}</th>`).join('')}</tr>${comparison.rows.map(r=>`<tr><td>${escHtml(r.label)}</td><td>${r.main?t('Yes','نعم'):t('No','لا')}</td>${r.competitors.map(c=>`<td>${c===null?t('N/A','لا ينطبق'):c?t('Yes','نعم'):t('No','لا')}</td>`).join('')}</tr>`).join('')}</table></div>`:''}${main.articleSamples?.length?`<div class="section-heading"><h2>${t('Article samples (up to 2)','عينة المقالات (حتى مقالتين)')}</h2></div><div class="card">${main.articleSamples.map(a=>`<div class="fact-row"><span class="url">${escHtml(a.url)}</span><strong>${a.status==='ok'?escHtml(a.title)+' · '+a.wordCount+' '+t('words','كلمة')+' · '+escHtml(a.schemaTypes.join(', ')||t('No schema detected','لم تُكتشف بيانات منظمة')):escHtml(a.reason)}</strong></div>`).join('')}<p>${t('Fetched HTML only, not a content-quality judgment.','HTML فقط، وليس حكماً على جودة المحتوى.')}</p></div>`:''}<div class="result-note">${coverage}<br>${t('Raw HTML analysis; article samples listed separately. No JavaScript rendering, no reputation assessment, no generated business claims.','تحليل HTML؛ عينات المقالات موضحة بشكل منفصل. دون تشغيل JavaScript، أو تقييم السمعة، أو اختلاق ادعاءات عن النشاط.')}</div><footer class="footer"><span>NEXORA</span><span>${t('Evidence first. Every time.','الدليل أولًا. في كل مرة.')}</span></footer></main></body></html>`;
}

export function buildReportPdf(result,lang='en') {
  const ar=lang==='ar',t=(en,a)=>ar?a:en,{business,main,competitors=[],comparison}=result;
  return textPdf({
    title:business.name,
    subtitle:`${business.url}\n${t('Site profile (heuristic)','نوع الموقع (تصنيف تقريبي)')}: ${ar?(PROFILE_AR[business.industry]||business.industry):business.industry}\n${t('Generated','تاريخ التقرير')}: ${new Date().toISOString().slice(0,16).replace('T',' ')} UTC`,
    lang,score:main.score.healthScore100,grade:main.score.grade,
    sections:[
      {heading:t('Measured findings','الملاحظات المقاسة'),lines:main.issues.map((x,i)=>`${String(i+1).padStart(2,'0')}   ${issueText(x,lang)}`)},
      {heading:t('Where gaps appear','أين تظهر الفجوات'),lines:[t('Gap points: lower is better.','نقاط الفجوة: الأقل أفضل.'),...Object.entries(main.score.parts).map(([k,v])=>`${(ar?AREAS_AR:AREAS_EN)[k]||k}: ${v}`)]},
      {heading:t('Page facts','بيانات الصفحة'),lines:[`${t('Title','العنوان')}: ${main.findings.title}`,`${t('Structured data','البيانات المنظمة')}: ${main.findings.schemaTypes.join(', ')||t('Not found','غير موجودة')}`,`${t('Forms / phone links','النماذج / روابط الاتصال')}: ${main.findings.forms} / ${main.findings.telLinks}`,`${t('Homepage words','كلمات الصفحة')}: ${main.findings.wordCount}`,`${t('Service / location links','روابط الخدمات / المواقع')}: ${main.findings.servicePageLinks} / ${main.findings.locationPageLinks}`,`${t('Response / HTML size','الاستجابة / حجم الصفحة')}: ${(main.metrics.ttfbSeconds??0).toFixed(2)}s / ${Math.round((main.metrics.homepageBytes??0)/1024)} KB`]},
      ...(main.articleSamples?.length?[{heading:t('Article samples, not quality ratings','عينة المقالات، دون تقييم الجودة'),lines:main.articleSamples.map(a=>a.status==='ok'?`${a.title}: ${a.wordCount} ${t('words','كلمة')} | ${a.url}`:`${a.url}: ${a.reason}`)}]:[]),
      ...(competitors.length?[{heading:t('Competitor comparison','مقارنة المنافسين'),lines:competitors.map(c=>`${c.domain}: ${c.score.healthScore100}/100 · ${t('Grade','التقدير')} ${c.score.grade}`)}]:[]),
      ...(comparison&&competitors.length?[{heading:t('Measured checks','المعايير المقاسة'),lines:comparison.rows.map(r=>`${r.label}: ${t('Your site','موقعك')} ${r.main?t('Yes','نعم'):t('No','لا')} | ${r.competitors.map(c=>c===null?t('N/A','لا ينطبق'):c?t('Yes','نعم'):t('No','لا')).join(' / ')}`)}]:[]),
    ],
    footer:coverageText(main.score,lang),
  });
}

/** Embedded free DejaVu Sans, Arabic joining and Unicode bidirectional layout. */
export function visualText(text) {
  const shaped = reshaper.ArabicShaper.convertArabic(String(text));
  return bidi.getReorderedString(shaped, bidi.getEmbeddingLevels(shaped));
}
export function textPdf(doc) {
  const pageW=612,pageH=792,marginX=48,top=694,bottom=66,width=516;
  const measure=(s,size)=>[...visualText(s)].reduce((n,c)=>n+(FONT_MAP[c.codePointAt(0)]?.[1]??1230)*size/UNITS,0);
  const wrap=(input,size)=>String(input).split('\n').flatMap(piece=>{
    let lines=[],line='';
    for(const word of piece.split(' ')) {
      if(line&&measure(line+' '+word,size)>width){lines.push(line);line='';}
      for(const c of (line?' ':'')+word){if(line&&measure(line+c,size)>width){lines.push(line);line='';}line+=c;}
    }
    lines.push(line);return lines;
  });
  const logical=[];
  if(doc.score!==undefined){logical.push({text:doc.lang==='ar'?'تقرير فحص الموقع':'WEBSITE AUDIT',size:9,kind:'kicker'});logical.push({text:'',size:7});}
  const add=(text,size)=>wrap(text,size).forEach(text=>logical.push({text,size}));
  if(doc.title)add(doc.title,20);
  if(doc.subtitle){add(doc.subtitle,9);add('',10);}
  if(doc.score!==undefined){logical.push({text:String(doc.score)+'/100',size:36,kind:'score'});add((doc.lang==='ar'?'صحة الموقع · التقدير ':'Site health · Grade ')+doc.grade,11);add('',14);}
  for(const section of doc.sections||[]){if(section.heading){add('',14);logical.push({text:section.heading,size:13,kind:'heading'});}for(const line of section.lines||[])add(line,11);}
  if(doc.footer){add('',14);const start=logical.length;add(doc.footer,8);for(let i=start;i<logical.length;i++)logical[i].kind='note';}
  const pages=[];let current=[],y=top;
  for(const line of logical){const h=line.size+(line.size<12?5:7);if(y-h<bottom&&current.length){pages.push(current);current=[];y=top;}current.push({...line,y});y-=h;}
  if(current.length)pages.push(current);
  const objects=[],push=b=>(objects.push(b),objects.length);
  const fontData=atob(FONT_BASE64);
  const fileNum=push(`<< /Length ${fontData.length} /Length1 ${fontData.length} >>\nstream\n${fontData}\nendstream`);
  const descNum=push(`<< /Type /FontDescriptor /FontName /DejaVuSans /Flags 32 /FontBBox [-1021 -463 1793 1232] /ItalicAngle 0 /Ascent 928 /Descent -236 /CapHeight 729 /StemV 80 /FontFile2 ${fileNum} 0 R >>`);
  const used=new Map();
  const encode=text=>[...visualText(text)].map(c=>{const cp=c.codePointAt(0),entry=FONT_MAP[cp];if(!entry)throw new Error('PDF font does not support U+'+cp.toString(16));const [gid,w]=entry;used.set(gid,{c,w});return gid.toString(16).padStart(4,'0');}).join('');
  const textCommand=(text,size,x,y,color)=>`${color} rg BT /F1 ${size} Tf ${x.toFixed(2)} ${y.toFixed(2)} Td <${encode(text)}> Tj ET`;
  const ink='0.09 0.17 0.16',green='0.09 0.39 0.31',muted='0.38 0.44 0.41';
  const contents=pages.map((page,index)=>{
    const cmds=['0.09 0.39 0.31 rg 0 784 612 8 re f',textCommand('NEXORA',15,48,748,green),'0.85 0.89 0.85 RG 0.6 w 48 726 m 564 726 l S'];
    for(const l of page){
      const isRtl=/[\u0600-\u06ff]/.test(l.text)&&doc.lang==='ar';
      const x=isRtl?564-measure(l.text,l.size):48;
      cmds.push(textCommand(l.text,l.size,x,l.y,l.kind==='score'||l.kind==='kicker'?green:l.kind==='note'?muted:ink));
      if(l.kind==='heading')cmds.push(`0.85 0.89 0.85 RG 0.5 w 48 ${l.y-8} m 564 ${l.y-8} l S`);
    }
    cmds.push('0.85 0.89 0.85 RG 0.6 w 48 48 m 564 48 l S',textCommand('NEXORA / '+(doc.lang==='ar'?'الدليل أولًا':'Evidence first'),8,48,30,muted),textCommand(String(index+1)+' / '+pages.length,8,536,30,muted));
    return cmds.join('\n');
  });
  const entries=[...used.entries()].sort((a,b)=>a[0]-b[0]);
  const cidNum=push(`<< /Type /Font /Subtype /CIDFontType2 /BaseFont /DejaVuSans /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor ${descNum} 0 R /CIDToGIDMap /Identity /W [${entries.map(([g,{w}])=>`${g} [${Math.round(w*1000/UNITS)}]`).join(' ')}] >>`);
  const utf16=s=>Array.from({length:s.length},(_,i)=>s.charCodeAt(i).toString(16).padStart(4,'0')).join('');
  let cmap='/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def /CMapName /DejaVu-UCS def /CMapType 2 def 1 begincodespacerange <0000> <ffff> endcodespacerange\n';
  for(let i=0;i<entries.length;i+=100){const chunk=entries.slice(i,i+100);cmap+=chunk.length+' beginbfchar\n'+chunk.map(([g,{c}])=>`<${g.toString(16).padStart(4,'0')}> <${utf16(c)}>`).join('\n')+'\nendbfchar\n';}
  cmap+='endcmap CMapName currentdict /CMap defineresource pop end end';
  const mapNum=push(`<< /Length ${cmap.length} >>\nstream\n${cmap}\nendstream`);
  const fontNum=push(`<< /Type /Font /Subtype /Type0 /BaseFont /DejaVuSans /Encoding /Identity-H /DescendantFonts [${cidNum} 0 R] /ToUnicode ${mapNum} 0 R >>`);
  const pageNums=[];for(const cmds of contents){const n=push(`<< /Length ${cmds.length} >>\nstream\n${cmds}\nendstream`);pageNums.push(push(`CONTENTS:${n}`));}
  const pagesNum=push('');pageNums.forEach(n=>{const content=objects[n-1].split(':')[1];objects[n-1]=`<< /Type /Page /Parent ${pagesNum} 0 R /MediaBox [0 0 ${pageW} ${pageH}] /Resources << /Font << /F1 ${fontNum} 0 R >> >> /Contents ${content} 0 R >>`;});
  objects[pagesNum-1]=`<< /Type /Pages /Kids [${pageNums.map(n=>`${n} 0 R`).join(' ')}] /Count ${pages.length} >>`;
  const catalog=push(`<< /Type /Catalog /Pages ${pagesNum} 0 R >>`);let out='%PDF-1.4\n';const offsets=[0];objects.forEach((b,i)=>{offsets.push(out.length);out+=`${i+1} 0 obj\n${b}\nendobj\n`;});const xref=out.length;
  out+=`xref\n0 ${objects.length+1}\n0000000000 65535 f \n`;for(let i=1;i<=objects.length;i++)out+=`${String(offsets[i]).padStart(10,'0')} 00000 n \n`;out+=`trailer\n<< /Size ${objects.length+1} /Root ${catalog} 0 R >>\nstartxref\n${xref}\n%%EOF`;
  return Uint8Array.from(out,c=>c.charCodeAt(0));
}
