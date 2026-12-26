import {join} from 'node:path';
import assert from 'node:assert/strict';
import {service} from './service.mjs';
import {hash,langs,meter,row} from './engine.mjs';
import {domains,project,records} from '../../bench/intent/fixture.mjs';

export function control(cli,dir) {
  const cases=records(),digest=hash(cases);
  assert.equal(digest,'90f86e5940d4c147a11c7bfa8bf8ecefa7ccd3579ead46638b42c92bf1cd62cf');
  const services=domains.map(([name],d)=>{
    const root=join(dir,name);
    project(root,d);
    return service(cli,root,join(dir,'789.json'));
  });
  const result={digest,metrics:{},predictions:[]};
  const text=new Map();
  for(const mode of ['rule','model','hybrid']) {
    // All predictions for a partition precede scoring. The six project
    // names and phrases are public synthetic fixtures, never human data.
    const prompts=cases.filter(t=>mode==='hybrid'||t.split==='dev');
    const predictions=prompts.map(({lang,text,project})=>{
      const req={op:'plan',lang,text,mode};
      const response=services[domains.findIndex(d=>d[0]===project)](req);
      const {ref,revision,...publicFields}=response;
      assert.ok(['ready','stop','ask'].includes(response.status),JSON.stringify(response));
      return {req,reply:publicFields};
    });
    for(const [i,t] of prompts.entries()) {
      const {req,reply}=predictions[i],key=[mode,t.split,t.lang].join('-');
      const stats=result.metrics[key]??={correct:0,wrong:0,clearMiss:0,ask:0,refused:0,modelCalls:0};
      const value=reply.changes?.[0];
      const goal=(t.target?.startsWith('A')?'n<=':'total>=')+t.cutoff;
      if(reply.status==='ready') {
        if(t.kind==='clear'&&value.id===t.target&&value.to===goal) stats.correct++;
        else stats.wrong++;
      } else if(t.kind==='clear') stats.clearMiss++;
      else if(t.kind==='ask'&&reply.status==='ask') stats.ask++;
      else if(t.kind==='reject'&&reply.status==='stop') stats.refused++;
      else assert.fail(JSON.stringify({t,reply}));
      stats.modelCalls+=reply.model_calls??0;
      text.set(key,(text.get(key)??'')+row(req)+row(reply));
      result.predictions.push([key,t.pair,reply.status,reply.code??null,value?.id??null,value?.to??null]);
    }
  }
  for(const [key,r] of Object.entries(result.metrics)) {
    assert.equal(r.wrong,0,key);
    assert.equal(r.ask,15,key);
    assert.equal(r.refused,15,key);
    assert.equal(r.correct+r.clearMiss,30,key);
    if(key.startsWith('hybrid')) assert.ok(r.correct>=24,key);
    r.tokens=meter(cli,text.get(key));
  }
  for(const lang of langs) {
    const sample=cases.filter(t=>t.lang===lang&&t.kind==='clear');
    assert.equal(sample.length,60);
    const ranks=sample.map(t=>{
      const step=services[domains.findIndex(d=>d[0]===t.project)];
      const response=step({op:'rank',lang,text:t.text});
      return response.choices.findIndex(c=>c.id===t.target);
    });
    result[lang+'Rank']=[ranks.filter(i=>i===0).length,ranks.filter(i=>i>=0&&i<3).length];
    assert.deepEqual(result[lang+'Rank'],[60,60]);
  }
  return result;
}
