// A reproducible offline trial. No user project paths, shell commands or
// network services. Only generated test copies ever receive write grants.
import {mkdtempSync,realpathSync,readFileSync,writeFileSync,mkdirSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
import {service} from './scripts/intent/service.mjs';
import {row,meter,hash} from './scripts/intent/engine.mjs';
import {expandTable} from './scripts/intent/table.mjs';

const home=fileURLToPath(new URL('.',import.meta.url));
const cli=process.env.AHSARE_CLI?resolve(process.env.AHSARE_CLI):join(home,process.platform==='win32'?'ahsare.exe':'ahsare');
const args=process.argv.slice(2);
const verify=args[0]==='--verify',tr=args[0]==='tr',lang=tr?'tr':'en';
const say=(en,turkish)=>console.log(tr?turkish:en);
const encodings=['o200k_base','cl100k_base'];
const methods=['single','batch','table'];
const temp=realpathSync(mkdtempSync(join(tmpdir(),'ahsare-proof-')));
for(const key of ['INTENT','MEMORY','UNDO']) process.env['AHSARE_'+key+'_DIR']=join(temp,key);

// Literal expected cutoffs are computed independently from the parser.
// Every fixture contains six editable files, one protected spare and a policy.
function fixture(i) {
  const scale=500+100*i,percent=40-5*i,limit=20+i;
  const specs=[
    ['SHIP','free shipping','ücretsiz kargo',scale,scale*(100-percent)/100,
      'Reduce free shipping for gold members by '+percent+'%.','Altın üyeler için ücretsiz kargo %'+percent+' azalt.'],
    ['CART','cart size','sepet boyutu',50,50+limit,
      'Increase cart size by '+limit,'Sepet boyutu '+limit+' artır'],
    ['STOCK','inventory','stok',80,80-limit,
      'Reduce inventory by '+limit,'Stok '+limit+' azalt'],
    ['DAYS','return period','iade süresi',30,limit-1,
      'Return period below '+limit,'İade süresi '+limit+' altı'],
    ['LIMIT','order limit','sipariş sınırı',100,limit,
      'Order limit at most '+limit,'Sipariş sınırı en fazla '+limit],
    ['PACK','package size','paket boyutu',60,limit+2,
      'Change package size from 60 to '+(limit+2),"Paket boyutu 60'tan "+(limit+2)+["'ye","'e","'e","'e","'ya"][i]+' çek']
  ];
  const terms={},before={},after={},requests={en:[],tr:[]};
  for(const [id,en,tr,old,n,a,b] of specs) {
    const ship=id==='SHIP',name=id.toLowerCase()+'_rule';
    terms[id]={unit:ship?'TRY':'count',terms:{en:[en],tr:[tr]}};
    if(ship) Object.assign(terms[id],{guard:'gold=true',scope:{en:['gold members'],tr:['altın üyeler']}});
    const render=value=>'# @id '+id+'\nfn '+name+'('+(ship?'gold: Bool, ':'')+'n: Int) -> Bool:\n    return '+
      (ship?'gold and n >= ':'n <= ')+value+'\n';
    before[name+'.ahs']=render(old);
    after[name+'.ahs']=render(n);
    requests.en.push(a);requests.tr.push(b);
  }
  for(const files of [before,after]) {
    files['intent.json']=JSON.stringify(terms);
    files['ahsare.never']='never @id:SHIP n=..199=>true\n';
    files['spare.ahs']='# @id SPARE\nfn spare(n: Int) -> Bool:\n    return n >= 500\n';
  }
  return {requests,before,after};
}
function open(files) {
  const project=mkdtempSync(join(temp,'shop-'));
  mkdirSync(join(project,'.git'));
  for(const [p,data] of Object.entries(files)) writeFileSync(join(project,p),data);
  return {step:service(cli,project),check(expected) {
    for(const [p,data] of Object.entries(expected)) assert.ok(readFileSync(join(project,p)).equals(Buffer.from(data)),p);
  }};
}

function trial(f,lang,method) {
  const {step,check}=open(f.before);
  const traffic={request:'',response:''};
  const exchange=req=>{
    const reply=step(req);
    traffic.request+=row(req);traffic.response+=row(reply);
    return reply;
  };
  const sets=method==='single'?f.requests[lang]:[f.requests[lang]];
  const changes=[];
  let proofs=0;
  for(const text of sets) {
    const result=exchange({op:'plan',lang,text,...(method==='table'?{format:'table'}:{})});
    assert.equal(result.status,'ready',JSON.stringify(result));
    const plan=method==='table'?expandTable(result):result;
    assert.equal(plan.model_calls,0);
    assert.ok(plan.proofs>=plan.changes.length);
    proofs+=plan.proofs;
    changes.push(...plan.changes);
    const auth=exchange({op:'authorize',ref:plan.ref,revision:plan.revision});
    assert.equal(auth.status,'approved');
    const written=exchange({op:'apply',grant:auth.grant});
    assert.deepEqual(written,{status:'applied',revision:plan.revision});
  }
  check(f.after);
  assert.equal(changes.length,6);
  const tokens={};
  for(const encoding of encodings) {
    const request=meter(cli,traffic.request,encoding),response=meter(cli,traffic.response,encoding);
    tokens[encoding]={request,response,total:request+response};
  }
  return {changes,proofs,tokens};
}

function challenge(f,lang) {
  const {step,check}=open(f.before);
  const text=[...f.requests[lang]];
  text[0]=lang==='tr'?'Altın üyeler için ücretsiz kargo 100 yap':'Set free shipping for gold members to 100';
  // Put the prohibited operation last. None of the five valid edits may leak.
  text.push(text.shift());
  const r=step({op:'plan',lang,text,format:'table'});
  assert.equal(r.code,'E_NEVER',JSON.stringify(r));
  assert.ok(!r.ref&&!r.grant);
  check(f.before);
  return r;
}

function main() {
  if(![undefined,'en','tr','--verify'].includes(args[0])) throw Error('node demo.mjs [en|tr|--verify]');
  const reports=[];
  for(let i=0;i<(verify?5:1);i++) {
    const f=fixture(i);
    let same;
    for(const l of verify?['en','tr']:[lang]) {
      const bad=challenge(f,l);
      const scores={};
      for(const method of methods) {
        const {changes,tokens,proofs}=trial(f,l,method);
        same??=changes;
        assert.deepEqual(changes,same);
        scores[method]={tokens,proofs};
      }
      if(!verify) {
        say('Ahsare  /  Six verified edits  /  Offline','Ahsare  /  Doğrulanmış altı değişiklik  /  Çevrimdışı');
        for(const [j,c] of same.entries()) console.log(f.requests[l][j]+'   '+c.id+'   '+c.from+' → '+c.to+' '+c.guard);
        say('Six files match. The unrelated rule is unchanged. Model calls: 0.',
            'Altı dosya eşleşti. İlgisiz kural korundu. Model çağrısı: 0.');
        console.log('E_NEVER  '+bad.message);
        say('A forbidden sixth edit left every file untouched.','Yasak altıncı işlemde hiçbir dosya değişmedi.');
        say('Interface tokens   separate / batch / table','Arayüz tokenları   tek tek / toplu / tablo');
        for(const e of encodings) {
          const totals=methods.map(m=>scores[m].tokens[e].total);
          console.log(e+'   '+totals.join(' / ')+'   ('+(100*(totals[2]/totals[0]-1)).toFixed(1)+'%)');
        }
        say('Synthetic example. Includes preview, approval and write. No agent billing measured.',
            'Yapay örnek. Önizleme, onay ve yazma dahil. Ajan faturası ölçülmedi.');
      }
      reports.push({i,lang:l,expected:hash(f.after),changes:hash(same),blocked:bad.code,scores});
    }
  }
  if(verify) console.log(JSON.stringify({os:process.platform,reports}));
}
try {main();} finally {rmSync(temp,{recursive:true,force:true});}
