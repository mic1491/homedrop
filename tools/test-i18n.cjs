const assert=require('assert/strict');
const fs=require('fs'),vm=require('vm');
const code=fs.readFileSync('web/localized/i18n.js','utf8').replace(/HDI18N\.init\(\);\s*$/,'')+'\nthis.HDI18N = HDI18N;';
function lang(browser,choice){
 const s={navigator:{languages:[browser],language:browser},localStorage:{getItem:()=>choice}};
 vm.runInNewContext(code,s);
 return s.HDI18N;
}
const cases=[['zh-TW','zh-Hant','檔案'],['zh-CN','zh-Hans','文件'],['ja-JP','ja','ファイル'],['en-US','en','Files'],['ko-KR','ko','파일'],['de-DE','de','Dateien'],['fr-FR','en','Files']];
for(const [browser,expected,files] of cases){
 const hd=lang(browser,null);assert.equal(hd.lang,expected);assert.equal(hd.t('檔案'),files);
}
assert.equal(lang('en-US','ja').t('設定'),'設定');
assert.equal(lang('ja-JP','en').t('設定'),'Settings');
assert.equal(lang('zh-HK','auto').lang,'zh-Hant');
assert.equal(lang('en-US','invalid').lang,'en');
assert.equal(lang('en-US',null).t('客戶自行命名的檔案'), '客戶自行命名的檔案');
assert.equal(lang('en-US',null).h('<script>'), '&lt;script&gt;');
const app=fs.readFileSync('web/localized/app.js','utf8');
assert(app.includes('esc(e.name)')&&app.includes('esc(s.name)')&&app.includes('esc(s.path)'));
assert(app.includes('HDI18N.h("我有授權碼")')||app.includes('HDI18N.t("我有授權碼")'));
for(const f of ['index','share','request','ca'])assert(fs.readFileSync('web/localized/'+f+'.html','utf8').includes('<script src="/i18n.js"></script>'));
console.log('PASS: 6 locales, detection, stored override, fallback, HTML escaping, data paths preserved, 4 pages load language module');
