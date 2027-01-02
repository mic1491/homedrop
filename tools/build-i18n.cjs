/* Generate statically-localized frontend from the original Chinese source.
   Only authored text gets transformed; no runtime document or file-name translation.
   Run with Node 22; generated assets are committed so Rust builds don't require Node. */
const fs=require('fs');
const vm=require('vm');
const context={exports:{}};vm.runInNewContext(process.binding('natives')['internal/deps/acorn/acorn/dist/acorn'],context);
const acorn=context.acorn||context.exports;
const locales=['en','ja','zh-Hans','ko','de'];
const catalog=Object.create(null);
for(const line of fs.readFileSync('tools/locale.tsv','utf8').split(/\r?\n/)){
 if(!line||line.startsWith('#'))continue;
 const [key,...values]=line.split('\t');
 if(values.length!==locales.length||values.some(x=>!x)||catalog[key])throw Error('Invalid entry: '+key);
 catalog[key]=values;
}
const messages=new Set(), unused=new Set(Object.keys(catalog));
const han=/[\u3400-\u9fff]/;
const htmlTags=/<(?:[a-z!\/]|\uE000)/i;
const mapKey=(key,html)=>{
 messages.add(key);
 if(!catalog[key])return null;
 unused.delete(key);
 return `HDI18N.${html?'h':'t'}(${JSON.stringify(key)})`;
};
function walk(node,cb,parent=null){
 if(!node||typeof node!=='object')return;
 if(node.type)cb(node,parent);
 Object.entries(node).forEach(([k,v])=>{if(k==='loc')return;if(Array.isArray(v))v.forEach(c=>walk(c,cb,node));else if(v&&typeof v==='object')walk(v,cb,node);});
}
function spans(s,html){
 const out=[];
 function add(start,end){
  let a=s.slice(start,end), l=a.match(/^\s*/)[0].length,r=a.match(/\s*$/)[0].length,key=a.trim();
  if(han.test(key)&&!key.includes('\uE000')&&end-r>start+l)out.push({start:start+l,end:end-r,key});
 }
 if(!html){add(0,s.length);return out;}
 const re=/<[^>]*>/g;let m,last=0;
 while((m=re.exec(s))){
  add(last,m.index);
  const attr=/\b(?:placeholder|title|aria-label|alt)\s*=\s*(["'])(.*?)\1/g;let a;
  while((a=attr.exec(m[0]))){const i=m.index+a.index+a[0].indexOf(a[1])+1;add(i,i+a[2].length);}
  last=re.lastIndex;
 }
 add(last,s.length);return out;
}
function replaceSpans(s,sp,asTemplate,html){
 let cur=0,parts=[]; const raw=x=>x.replace(/\\/g,'\\\\').replace(/`/g,'\\`').replace(/\$\{/g,'\\${');
 let any=false;
 for(const x of sp){const code=mapKey(x.key,html);if(!code)continue;any=true;const chunk=s.slice(cur,x.start);parts.push(asTemplate?raw(chunk):JSON.stringify(chunk));parts.push(asTemplate?'\${'+code+'}':code);cur=x.end;}
 if(!any)return null;
 parts.push(asTemplate?raw(s.slice(cur)):JSON.stringify(s.slice(cur)));
 return asTemplate?parts.join(''):'('+parts.join('+')+')';
}
function localizeJS(s){
 // Locale-sensitive format, respecting user's selected language.
 s=s.replace(/(toLocale(?:TimeString|DateString|String)|Intl\.Collator)\('zh-(?:TW|Hant)'/g,'$1(HDI18N.lang');
 const ast=acorn.parse(s,{ecmaVersion:'latest',locations:true});
 const edits=[];
 walk(ast,(n,p)=>{
  if(n.type==='Literal'&&typeof n.value==='string'&&han.test(n.value)){
   // Keep internal comparisons, keys, regexes, protocol fields and paths stable.
   if(p?.type==='BinaryExpression'&&['===','!==','==','!='].includes(p.operator)||p?.type==='Property'&&p.key===n||p?.type==='SwitchCase'&&p.test===n||/^(?:\/|#\/)/.test(n.value))return;
   const html=htmlTags.test(n.value), sp=spans(n.value,html), code=replaceSpans(n.value,sp,false,html);
   if(code!==null)edits.push([n.start,n.end,code]);
  }else if(n.type==='TemplateLiteral'){
   const quasis=n.quasis,html=quasis.some(q=>htmlTags.test(q.value.cooked||''));
   // Join with sentinel so incomplete tags and attributes spanning ${} aren't interpreted as text.
   const joined=quasis.map(q=>q.value.cooked).join('\uE000');
   const bounds=[];let off=0;
   for(const q of quasis){bounds.push([off,off+q.value.cooked.length,q]);off+=q.value.cooked.length+1;}
   // Split text at interpolations to translate independent fragments without touching values.
   let all=spans(joined,html);
   // For plain templates, localize standalone quasis. For HTML text segments, separate dynamic holes,
   // keeping markup and user data out of the dictionary.
   if(!html)all=quasis.flatMap((q,i)=>spans(q.value.cooked,false).map(x=>({...x,start:x.start+bounds[i][0],end:x.end+bounds[i][0]})));
   else {
    // A text node containing a dynamic value is interpreted only as independent literal fragments.
    const re=/<[^>]*>/g;let m,last=0;const add=(a,b)=>{
      let start=a;for(let i=a;i<=b;i++)if(i===b||joined[i]==='\uE000'){let v=joined.slice(start,i);if(han.test(v)){let l=v.match(/^\s*/)[0].length,r=v.match(/\s*$/)[0].length;if(v.trim()&&!all.some(x=>x.start===start+l&&x.end===i-r))all.push({start:start+l,end:i-r,key:v.trim()});}start=i+1;}
    };
    while((m=re.exec(joined))){add(last,m.index);last=re.lastIndex;}add(last,joined.length);
   }
   for(const [a,b,q] of bounds){const sp=all.filter(x=>x.start>=a&&x.end<=b).sort((x,y)=>x.start-y.start).map(x=>({...x,start:x.start-a,end:x.end-a}));const code=replaceSpans(q.value.cooked,sp,true,html);if(code!==null)edits.push([q.start,q.end,code]);}
  }
 });
 edits.sort((a,b)=>b[0]-a[0]);
 let last=s.length;for(const [a,b,code] of edits){if(b>last)throw Error('Overlapping edits '+a+' '+b);s=s.slice(0,a)+code+s.slice(b);last=a;}
 acorn.parse(s,{ecmaVersion:'latest'});
 return s;
}
fs.mkdirSync('web/localized',{recursive:true});
const script=`/* HomeDrop internationalization — local only. */
const HDI18N = (() => {
  const rows = ${JSON.stringify(catalog)};
  const languages = ['en','ja','zh-Hans','ko','de'];
  const options = [['auto','🌐'],['zh-Hant','繁體中文'],['en','English'],['ja','日本語'],['zh-Hans','简体中文'],['ko','한국어'],['de','Deutsch']];
  function detect(l) {
    l=String(l||'').toLowerCase();
    if(l.startsWith('zh'))return /hans|cn|sg/.test(l)?'zh-Hans':'zh-Hant';
    return ['ja','ko','de','en'].find(x=>l.startsWith(x))||'en';
  }
  let preference='auto';
  try { const v=localStorage.getItem('hdLocale'); if(options.some(o=>o[0]===v))preference=v; } catch {}
  const lang = preference==='auto'?detect(navigator.languages?.[0]||navigator.language):preference;
  const i = languages.indexOf(lang);
  const t = key => i<0?key:(Object.prototype.hasOwnProperty.call(rows,key)?rows[key][i]||key:key);
  const h = key => t(key).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'})[c]);
  function init(){
    document.documentElement.lang=lang;
    // Localize initial static markup before any application/user content is rendered.
    const walker=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT);
    while(walker.nextNode()){
      const n=walker.currentNode; if(n.parentElement.closest('script,style,textarea'))continue;
      const txt=n.nodeValue.trim(); if(txt&&Object.prototype.hasOwnProperty.call(rows,txt))n.nodeValue=n.nodeValue.replace(txt,t(txt));
    }
    document.querySelectorAll('[placeholder],[title],[aria-label],[alt]').forEach(el=>{
      for(const a of ['placeholder','title','aria-label','alt'])if(el.hasAttribute(a))el.setAttribute(a,t(el.getAttribute(a)));
    });
    document.title=t(document.title);
    const select=document.createElement('select');select.className='hd-locale';
    select.setAttribute('aria-label',t('語言'));select.title=t('語言');
    options.forEach(([value,label])=>{const o=document.createElement('option');o.value=value;o.textContent=value==='auto'?'🌐 '+t('跟隨系統'):label;select.appendChild(o);});
    select.value=preference;
    const target=document.querySelector('.nav-row')||document.querySelector('.wrap')||document.body;
    if(target.classList.contains('nav-row'))target.appendChild(select);else{const wrapper=document.createElement('div');wrapper.className='hd-locale-bar';wrapper.appendChild(select);target.parentNode.insertBefore(wrapper,target);}
    select.addEventListener('change',()=>{if(!confirm(t('切換語言會重新載入此頁。請先完成正在進行的傳輸。'))){select.value=preference;return;}try{localStorage.setItem('hdLocale',select.value);}catch{select.value=preference;return;}location.reload();});
  }
  return Object.freeze({lang,t,h,init,detect});
})();
HDI18N.init();
`;
fs.writeFileSync('web/localized/i18n.js',script);
fs.writeFileSync('web/localized/app.js',localizeJS(fs.readFileSync('web/app.js','utf8')));
for(const file of ['index','share','request','ca','puff']){
 let s=fs.readFileSync('web/'+file+'.html','utf8');
 // External script runs before the app script/inline rendering.
 s=s.replace(/<script(?=\s|>)/,'<script src="/i18n.js"></script>\n<script');
 s=s.replace(/<script>([\s\S]*?)<\/script>/g,(_,js)=>'<script>'+localizeJS(js)+'</script>');
 fs.writeFileSync('web/localized/'+file+'.html',s);
}
console.log('Catalog',Object.keys(catalog).length,'covered source keys',messages.size-[...messages].filter(k=>!catalog[k]).length,'of',messages.size);
fs.writeFileSync('/tmp/hd-i18n-untranslated.json',JSON.stringify([...messages].filter(x=>!catalog[x]),null,2));
