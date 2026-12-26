// The Ahsare interpreter reads language and model inputs. The host resolves
// checked project facts and transports data. It never evaluates model text.
import {spawnSync} from 'node:child_process';
import {resolve,join,relative,isAbsolute} from 'node:path';
import {readFileSync,realpathSync,lstatSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {createHash} from 'node:crypto';

export const examples=fileURLToPath(new URL('../../examples/ai/intent/',import.meta.url));
export const hash=value=>createHash('sha256').update(JSON.stringify(value)).digest('hex');
export const fail=(code,detail='')=>{throw Object.assign(new Error(code),{reason:code,detail});};
export const row=x=>JSON.stringify(x)+'\n';
export const langs=['en','tr'];
export const messages={
 E_LANG:['Choose en or tr.','en veya tr seçin.'],
 E_SIZE:['Shorten the request.','İsteği kısaltın.'],
 E_TARGET:['Name a registered rule.','Kayıtlı bir kural belirtin.'],
 E_AMBIGUOUS:['Which rule?','Hangi kural?'],
 E_GRAMMAR:['Use one supported operation per sentence.','Her cümlede bir desteklenen işlem kullanın.'],
 E_SCOPE:['Which group?','Hangi grup?'],
 E_AMOUNT:['Check number separators, units and rounding.','Sayı ayraçlarını, birimi ve yuvarlamayı kontrol edin.'],
 E_OLD:['Refresh the starting value.','Başlangıç değerini güncelleyin.'],
 E_RANGE:['Choose a value from 0 to 999999999.','0 ile 999999999 arasında değer seçin.'],
 E_FRACTION:['Supply an exact amount in the stored unit.','Kayıt biriminde tam tutar verin.'],
 E_PERCENT:['Use a whole percentage from 0 to 100.','0–100 arasında tam yüzde kullanın.'],
 E_DIRECTION:['Check the direction of the comparison.','Karşılaştırma yönünü kontrol edin.'],
 E_NEVER:['A project rule forbids this result.','Proje kuralı bu sonucu yasaklıyor.'],
 E_PRESERVE:['A caller changes. Inspect the witness.','Çağıran değişiyor. Karşı örneği inceleyin.'],
 E_STALE:['Project changed. Preview again.','Proje değişti. Yeniden önizleyin.'],
 E_CONFLICT:['Resolve overlapping changes.','Çakışan değişiklikleri çözün.'],
 E_BUSY:['Another writer holds the lock.','Başka bir yazıcı kilidi tutuyor.'],
 E_ANSWER:['Choose one offered answer.','Sunulan yanıtlardan birini seçin.'],
 E_MODEL:['Check the trained model.','Eğitilmiş modeli kontrol edin.'],
 E_UNCERTAIN:['Restate the instruction explicitly.','İsteği açıkça yeniden yazın.'],
 E_AUTH:['A fresh local approval is required.','Yeni yerel onay gerekiyor.'],
 E_BUDGET:['Increase the response budget.','Yanıt bütçesini artırın.'],
 E_CONFIG:['Check project terms, IDs and scopes.','Proje terimlerini, kimlikleri ve grupları kontrol edin.'],
 E_RECOVERY:['Review the interrupted write.','Kesilen yazmayı inceleyin.'],
 E_REQUEST:['Check request fields.','İstek alanlarını kontrol edin.'],
 E_ENGINE:['The verifier stopped. Check the project.','Denetleyici durdu. Projeyi kontrol edin.']
};
export function issue(lang,code,extra={}) {
  return {status:'stop',code,message:(messages[code]??messages.E_ENGINE)[Number(lang==='tr')],...extra};
}
export function invoke(cli,args,input='',cwd=examples) {
  const r=spawnSync(resolve(cli),args,{input,cwd,timeout:60000,encoding:'utf8',maxBuffer:8*1024*1024,
    env:{...process.env,AHSARE_PYTHON:'0',AHSARE_JIT:'0',AHSARE_TOOLS:'',AHSARE_UNDO:'1'}});
  if(r.error||r.signal) fail('E_ENGINE');
  if(r.status) {
    const code=r.stderr.match(/\bE_[A-Z_]+\b/)?.[0]??'E_ENGINE';
    let detail='';
    if(['E_NEVER','E_PRESERVE'].includes(code)) {
      try { detail=JSON.parse(r.stderr).message.slice(0,320); } catch {detail=r.stderr.trim().slice(0,320);}
    }
    fail(code,detail);
  }
  return r.stdout.replaceAll('\r\n','\n');
}
export function ahs(cli,name,inputs,args=[]) {
  if(!inputs.length) return [];
  if(inputs.length>512) fail('E_SIZE');
  const raw=invoke(cli,['run','--interp','--all-checks','--no-return-value',join(examples,name+'.ahs'),'--',...args],inputs.map(row).join(''));
  const output=raw.trim().split('\n').map(s=>JSON.parse(s));
  if(output.length!==inputs.length) fail('E_ENGINE');
  return output;
}
export const train=(cli,seed=789)=>invoke(cli,['run','--interp','--all-checks','--no-return-value',join(examples,'train.ahs'),'--',join(examples,'grammar.txt'),String(seed)]);
export function inside(root,path) {
  const file=resolve(root,path),rel=relative(root,file);
  if(!rel||rel.startsWith('..')||isAbsolute(rel)||realpathSync(file)!==file||!lstatSync(file).isFile()) fail('E_CONFIG');
  return file;
}
function aliases(values) {
  if(!Array.isArray(values)||values.length>12||values.some(v=>typeof v!=='string'||!v.trim()||v.length>80||!/^\p{L}+(?: \p{L}+)*$/u.test(v))) fail('E_CONFIG');
  return values;
}
export function inspect(cli,root) {
  const native=(...args)=>JSON.parse(invoke(cli,args,'',root));
  const manual=native('intent','manual');
  const config=JSON.parse(readFileSync(inside(root,'intent.json'),'utf8'));
  const entries=Object.entries(config);
  if(!entries.length||entries.length>32) fail('E_CONFIG');
  const rules=[];
  for(const [id,d] of entries) {
    if(!/^[a-zA-Z0-9_]{1,64}$/.test(id)||!['TRY','kurus','count'].includes(d.unit)) fail('E_CONFIG');
    const functions=manual.functions.filter(f=>f.target===id);
    const f=functions[0];
    if(functions.length!==1||!f.isolated||!f.rule||!f.signature.endsWith('Bool uses=[]')) fail('E_CONFIG');
    const {result:r}=native('local','show','@id:'+id);
    if((d.guard??null)!==r.guard||!Number.isSafeInteger(r.cutoff)||r.cutoff<0||r.cutoff>999999999) fail('E_CONFIG');
    for(const lang of langs) {
      if(!aliases(d.terms?.[lang]).length) fail('E_CONFIG');
      if(Boolean(aliases(d.scope?.[lang]??[]).length)!==Boolean(r.guard)) fail('E_CONFIG');
    }
    rules.push({id,field:r.field,operator:r.operator,guard:r.guard??'',old:r.cutoff,unit:d.unit,terms:d.terms,scope:d.scope??null});
  }
  const version=hash([root,manual,config]);
  return {cli,root,manual,rules,version};
}
export const localized=(p,lang)=>p.rules.map(r=>({...r,terms:r.terms[lang],scopes:r.scope?.[lang]??[]}));
export const parse=(cli,inputs,alternate=false)=>ahs(cli,'parse',inputs,[join(examples,alternate?'alternate.txt':'grammar.txt')]);
export function extract(p,lang,text,allowAlternate=false) {
  if(!langs.includes(lang)) fail('E_LANG');
  if(typeof text!=='string'||!text.trim()||[...text].length>512||text!==text.normalize('NFC')) fail('E_REQUEST');
  const input=['parse',lang,text,localized(p,lang)];
  const read=alt=>parse(p.cli,[input],alt)[0];
  let rows=read(false),alternate=false;
  if(allowAlternate&&rows.every(r=>r.status==='stop')) {
    const more=read(true);
    if(more.some(r=>r.status!=='stop')) {rows=more;alternate=true;}
  }
  const candidates=rows.filter(r=>r.status!=='stop');
  if(!candidates.length) fail(rows.find(r=>r.reason!=='E_TARGET')?.reason??'E_TARGET');
  // Do not discard an otherwise valid second interpretation just because
  // its source cutoff or conversion differs from the first interpretation.
  if(rows.some(r=>['E_AMOUNT','E_OLD','E_DIRECTION','E_PERCENT','E_FRACTION','E_SCOPE','E_AMBIGUOUS'].includes(r.reason))) fail('E_AMBIGUOUS');
  return {candidates,alternate};
}
export function checked(p,plans,apply) {
  const goals=plans.map(r=>{
    const f=p.rules.find(t=>t.id===r.id);
    if(!f||['old','guard','field','operator','unit'].some(k=>r[k]!==f[k])||
       !Number.isSafeInteger(r.value)||r.value<0||r.value>999999999) fail('E_STALE');
    return 'goal @id:'+f.id+' '+f.field+f.operator+r.value;
  });
  const result=invoke(p.cli,['change','-','--strict','--json',...(apply?['--apply',apply]:['--diff'])],goals.join('\n')+'\n',p.root);
  return JSON.parse(result);
}
export function rank(p,lang,text) {
  const tokens=parse(p.cli,[['tokens',lang,text]])[0].map(t=>t[0]);
  return p.rules.map(r=>{
    const f=p.manual.functions.find(f=>f.target===r.id);
    const callers=p.manual.functions.filter(c=>c.calls.some(([path,name])=>path===f.path&&name===f.name));
    const overlap=words=>words.filter(w=>tokens.includes(w)).length;
    const alias=Math.max(...r.terms[lang].map(a=>overlap(a.toLowerCase().split(' '))));
    const scope=Math.max(0,...(r.scope?.[lang]??[]).map(a=>overlap(a.toLowerCase().split(' '))));
    const score=alias*10+scope*3+overlap([f.name,r.field,...callers.map(c=>c.name)]);
    return {id:r.id,score,signature:f.signature};
  }).filter(r=>r.score>0).sort((a,b)=>b.score-a.score||(a.id<b.id?-1:1)).slice(0,3);
}
export function meter(cli,value,encoding='o200k_base') {
  if(!['o200k_base','cl100k_base'].includes(encoding)) fail('E_REQUEST');
  return Number(invoke(cli,['tokens',encoding],value).trim());
}
