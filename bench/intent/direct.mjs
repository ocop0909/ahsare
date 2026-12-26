// Can the same jobs be completed without a language model? The simulated
// approver runs only on a fresh copy of the bundled two-rule fixture.
import {mkdtempSync,readFileSync,writeFileSync,mkdirSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import assert from 'node:assert/strict';
import {examples,langs} from '../../scripts/intent/engine.mjs';
import {service} from '../../scripts/intent/service.mjs';
import {job} from './jobs.mjs';
import {isolated} from './blind.mjs';

const cli=resolve(process.argv[2]);
const dir=mkdtempSync(join(tmpdir(),'ahsare-direct-'));
try {
  isolated(()=>{
    const source=join(dir,'rules.ahs');
    const original=readFileSync(join(examples,'shop','rules.ahs'),'utf8').replaceAll('\r\n','\n');
    mkdirSync(join(dir,'.git'));
    writeFileSync(join(dir,'intent.json'),readFileSync(join(examples,'shop','intent.json')));
    const step=service(cli,dir);
    for(const lang of langs) {
      let correct=0,modelCalls=0,replays=0;
      for(let i=0;i<30;i++) {
        const [id,n,en,tr]=job(i);
        const old=id==='SHIP'?'500':'80',field=id==='SHIP'?'total>=':'n<=';
        const expected=original.replace(' '+old+'\n',' '+n+'\n');
        assert.notEqual(expected,original);
        writeFileSync(source,original);
        const req={op:'plan',text:lang==='en'?en:tr,lang,task:lang+'-'+i};
        const plan=step(req);
        assert.equal(plan.status,'ready',JSON.stringify(plan));
        assert.equal(plan.changes.length,1);
        assert.equal(plan.changes[0].id,id);
        assert.equal(plan.changes[0].to,field+n);
        assert.equal(plan.changes[0].guard,id==='SHIP'?'gold=true':'');
        assert.ok(plan.proofs>0);
        modelCalls+=plan.model_calls;
        const auth=step({op:'authorize',ref:plan.ref,revision:plan.revision});
        assert.equal(auth.status,'approved');
        assert.equal(step({op:'apply',grant:auth.grant}).status,'applied');
        assert.equal(readFileSync(source,'utf8'),expected);
        correct++;
        const other=step({...req,lang:lang==='en'?'tr':'en',text:lang==='en'?tr:en});
        assert.equal(other.status,'already_applied');
        assert.equal(readFileSync(source,'utf8'),expected);
        replays++;
      }
      assert.equal(modelCalls,0);
      console.log(JSON.stringify({lang,correct,modelCalls,replays}));
    }
  });
} finally {rmSync(dir,{recursive:true,force:true});}
