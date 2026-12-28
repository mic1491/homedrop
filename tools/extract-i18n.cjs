const fs=require('fs'), vm=require('vm');
const context={exports:{}};vm.runInNewContext(process.binding('natives')['internal/deps/acorn/acorn/dist/acorn'],context);const acorn=context.acorn||context.exports;
const han=/[\u3400-\u9fff]/;
function spans(s,html){
 let out=[];
 function add(start,end){let a=s.slice(start,end); if(!han.test(a))return; let l=a.match(/^\s*/)[0].length,r=a.match(/\s*$/)[0].length;if(end-r>start+l)out.push({start:start+l,end:end-r,key:a.trim()});}
 if(!html){add(0,s.length);return out;}
 // These are source-only fragments, never interpolated user data. Localize text and human-facing attributes only.
 let re=/<[^>]*>/g,m,last=0;
 while((m=re.exec(s))){add(last,m.index); const attr=/\b(?:placeholder|title|aria-label|alt)\s*=\s*(["'])(.*?)\1/g;let a;while((a=attr.exec(m[0]))){let offset=m.index+a.index+a[0].indexOf(a[1])+1;add(offset,offset+a[2].length);}last=re.lastIndex;}
 add(last,s.length);
 return out;
}
function walk(n,cb,parent=null){if(!n||typeof n!=='object')return;if(n.type)cb(n,parent);for(const [k,v] of Object.entries(n)){if(k==='loc')continue;if(Array.isArray(v))for(const c of v)walk(c,cb,n);else if(v&&typeof v==='object')walk(v,cb,n);}}
function scan(s,cb){const ast=acorn.parse(s,{ecmaVersion:'latest',locations:true});walk(ast,(n,p)=>{
 if(n.type==='Literal'&&typeof n.value==='string'&&han.test(n.value)){
 if(p?.type==='BinaryExpression'&&['===','!==','==','!='].includes(p.operator)||p?.type==='Property'&&p.key===n||p?.type==='SwitchCase'&&p.test===n)return;
 cb(n,n.value,spans(n.value,/<[a-z/]/i.test(n.value)),false);
 }else if(n.type==='TemplateElement'&&han.test(n.value.cooked||'')){
 let html=p.quasis.some(q=>/<[a-z/]/i.test(q.value.cooked||''));
 cb(n,n.value.cooked,spans(n.value.cooked,html),true);
 }
 });}
if(require.main===module){let count=new Map();let files=['web/app.js',...['share','request','ca'].map(x=>'web/'+x+'.html')];for(let f of files){let s=fs.readFileSync(f,'utf8');if(f.endsWith('.html'))s=[...s.matchAll(/<script[^>]*>([\s\S]*?)<\/script>/g)].map(x=>x[1]).join('\n');scan(s,(n,v,sp)=>sp.forEach(x=>{const k=x.key;if(!count.has(k))count.set(k,[]);count.get(k).push(f+':'+n.loc.start.line);}));}
fs.writeFileSync('/tmp/hd-i18n-extracted.json',JSON.stringify([...count],null,2));console.log('Unique:',count.size);console.log([...count].sort((a,b)=>b[1].length-a[1].length).slice(0,180).map(([k,v])=>v.length+' '+k).join('\n'));}
module.exports={scan,spans};
