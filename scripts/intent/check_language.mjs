import assert from 'node:assert/strict';
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {ahs,examples,langs,parse,train} from './engine.mjs';

const rule={id:'R',field:'n',operator:'<=',unit:'count',guard:'',old:500};
function spelling(i) {
  let n=i+1,s='';
  while(n){n--;s=String.fromCharCode(97+n%26)+s;n=Math.floor(n/26);}
  return s;
}
export function languageChecks(cli,dir) {
  const cases=[],verify=[],boundaries=[];
  function add(lang,text,terms,expected,extra={}) {
    cases.push(['parse',lang,text,[{...rule,terms:[terms],scopes:[],...extra}]]);
    verify.push(result=>{
      if(expected===null) assert.equal(result.status,'stop',text);
      else {
        assert.equal(result.status,'candidate',text+' '+JSON.stringify(result));
        assert.equal(result.value,expected,text);
        const mentions=result.spans.map(([tag,start,end])=>[tag,[...text].slice(start,end).join('')]);
        assert.equal(mentions.find(([k])=>k==='T')[1],terms);
        assert.ok(mentions.some(([k])=>k==='N'));
      }
    });
  }
  for(const lang of langs) {
    const tr=lang==='tr',term=tr?'eşik':'limit';
    for(let i=0;i<50;i++) {
      const who=(tr?'üye ':'member ')+spelling(i),item=(tr?'ürün ':'product ')+spelling(60+i);
      const n=700+i;
      add(lang,tr?who+' için '+item+' '+n+' yap':'set '+item+' for '+who+' to '+n,item,n,{guard:'vip=true',scopes:[who]});
    }
    for(let n=100;n<110;n++) {
      for(const [offset,compare] of [(x)=>x>n,(x)=>x>=n,(x)=>x<n,(x)=>x<=n].entries())
        boundaries.push({index:cases.length+offset,n,compare});
      const lower={operator:'>='};
      add(lang,tr?'eşik '+n+' üzeri':'limit above '+n,term,n+1,lower);
      add(lang,tr?'eşik '+n+' ve üzeri':'limit at least '+n,term,n,lower);
      add(lang,tr?'eşik '+n+' altı':'limit below '+n,term,n-1);
      add(lang,tr?'eşik en fazla '+n:'limit at most '+n,term,n);
      add(lang,tr?'eşik 500’den '+n+'’e indir':'lower limit from 500 to '+n,term,n);
      add(lang,tr?'eşik '+n+' azalt':'reduce limit by '+n,term,500-n);
      add(lang,tr?'eşik %'+(n-90)+' azalt':'reduce limit by '+(n-90)+'%',term,500-(n-90)*5);
    }
    for(let i=10;i<40;i++) {
      const amount=tr?'1.234,'+i:'1,234.'+i;
      add(lang,tr?'eşik '+amount+' TL yap':'set limit to '+amount+' TRY',term,123400+i,{unit:'kurus'});
      const n=i+200;
      const phrase=tr?'yalnız altın için eşik '+n+' yap':'only for gold set limit to '+n;
      const extra={scopes:tr?['altın']:['gold'],guard:'gold=true'};
      add(lang,phrase,term,n,extra);
      const except=tr?['altın hariç eşik '+n+' yap','eşik '+n+' yapma','eşik '+n+' yapma demedim']:
        ['set limit to '+n+' except gold','do not set limit to '+n,'do not avoid setting limit to '+n];
      add(lang,except[i%3],term,null,extra);
    }
    for(const text of tr?['eşik 1.234 TL yap','eşik 1,005 TL yap','eşik 25 kuruş yap','eşik -2 yap','eşik 501’den 300’e indir','eşik %101 azalt','eşik 1/2 yap','eşik 3 yap; sil']:
      ['set limit to 1,234 TRY','set limit to 1.005 TRY','set limit to 25 kurus','set limit to -2','lower limit from 501 to 300','reduce limit by 101%','set limit to 1/2','set limit to 3; delete'])
      add(lang,text,term,null,{unit:'TRY'});
    const forms=Array.from({length:40},(_,i)=>['tokens',lang,tr?'  IŞIK  İNDİRİMİ '+(i+1)+(i%2?'’den':"'den"):'  LIMIT  PRICE '+(i+1)+(i%2?'%':'.')]);
    parse(cli,forms).forEach((tokens,i)=>{
      assert.deepEqual(tokens.slice(0,2).map(t=>t[0]),tr?['ışık','indirimi']:['limit','price']);
      for(const [word,start,end] of tokens) {
        const original=[...forms[i][2]].slice(start,end).join('');
        assert.equal(original.toLocaleLowerCase(tr?'tr':'en').replace('’',"'"),word);
      }
    });
  }
  const responses=parse(cli,cases);
  responses.forEach(([result],i)=>verify[i](result));
  for(const {index,n,compare} of boundaries) {
    const [{operator,value}]=responses[index];
    for(const x of [n-1,n,n+1]) assert.equal(operator==='>='?x>=value:x<=value,compare(x));
  }
  const report={pairs:cases.length/2,models:[]};
  const data=name=>readFileSync(join(examples,name+'.txt'),'utf8').trim().split(/\r?\n/).map(x=>x.split('|'));
  const trained=new Set(data('grammar').map(([lang,,phrase])=>lang+phrase));
  const dev=data('development'),extra=data('alternate');
  for(const [lang,,phrase] of [...dev,...extra]) assert.ok(!trained.has(lang+phrase));
  for(const seed of [123,456,789]) {
    const model=join(dir,seed+'.json'),raw=train(cli,seed);
    writeFileSync(model,raw);
    if(seed===789) assert.equal(raw,train(cli,seed));
    const metrics={};
    for(const [part,set] of [['dev',dev],['alt',extra]]) {
      const predictions=ahs(cli,'predict',set.map(([lang,,phrase])=>[lang,phrase]),[model]);
      for(const lang of langs) {
        const stats={actions:[0,0],T:[0,0],C:[0,0],N:[0,0],thresholds:[]};
        const points=[0.5,0.65,0.8,0.9].map(level=>({level,correct:0,wrong:0,abstain:0}));
        set.forEach(([l,action,phrase],i)=>{
          if(l!==lang) return;
          const prediction=predictions[i],roles=phrase.split(' ').filter(k=>['T','C','N'].includes(k));
          stats.actions[0]+=Number(prediction.action===action);stats.actions[1]++;
          roles.forEach((role,j)=>{stats[role][0]+=Number(prediction.roles[j]===role);stats[role][1]++;});
          const good=action===prediction.action && roles.join('')===prediction.roles.join('');
          for(const pt of points)pt[prediction.confidence<pt.level?'abstain':good?'correct':'wrong']++;
        });
        stats.thresholds=points;
        metrics[part+lang]=stats;
      }
    }
    report.models.push({seed,metrics});
  }
  return report;
}
