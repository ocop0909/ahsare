// Development partition only. The optional existing local-say adapter
// invokes its bundled Python parser. The new intent model never needs it.
import {join,resolve} from 'node:path';
import {mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {domains,project,records} from './fixture.mjs';
import {invoke,langs} from '../../scripts/intent/engine.mjs';
const cli=resolve(process.argv[2]),dir=mkdtempSync(join(tmpdir(),'ahsare-base-'));
process.env.AHSARE_MEMORY_DIR=join(dir,'memory');
process.env.AHSARE_UNDO_DIR=join(dir,'undo');
try {
  const report={};
  for(let d=0;d<3;d++) {
    const root=join(dir,domains[d][0]);
    const {name,glossary}=project(root,d);
    for(const [id,t] of Object.entries(glossary))
      invoke(cli,['agent','term','@id:'+id,t.unit,...t.terms.en,...t.terms.tr,'--encoding','bytes'],'',root);
    for(const lang of langs) {
      const tasks=records().filter(t=>t.project===name&&t.lang===lang&&t.split==='dev');
      const stats=report[lang]??={correct:0,wrong:0,ask:0,stop:0};
      for(const t of tasks) {
        try {
          const parsed=JSON.parse(invoke(cli,['local','say',t.text],'',root));
          const change=parsed.changes?.[0];
          if(parsed.status==='ready') {
            const to=(t.target?.startsWith('A')?'n<=':'total>=')+t.cutoff;
            stats[change.target==='@id:'+t.target&&change.to===to?'correct':'wrong']++;
          } else stats[parsed.status==='ask'?'ask':'stop']++;
        } catch {stats.stop++;}
      }
    }
  }
  console.log(JSON.stringify(report));
} finally {rmSync(dir,{recursive:true,force:true});}
