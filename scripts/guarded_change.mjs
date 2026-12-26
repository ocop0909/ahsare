// Serialize cooperating writers using the same project root. The CLI
// remains responsible for strict proofs, revision validation and undo.
import {mkdirSync,realpathSync,rmdirSync} from 'node:fs';
import {resolve,join} from 'node:path';
import {spawnSync} from 'node:child_process';
const [cli,root,action,revision,...extra]=process.argv.slice(2);
let held=false,lock;
try {
  if(!cli || !root || extra.length ||
      !['preview','apply','undo'].includes(action) ||
      (action==='apply'?!/^[a-f0-9]{16}$/.test(revision??''):revision!==undefined))
    throw Error('expected CLI ROOT preview|apply REV|undo');
  const cwd=realpathSync(root);
  lock=join(cwd,'.ahsare-change.lock');
  try {
    mkdirSync(lock,{mode:0o700});
    held=true;
  } catch(e) {
    if(e.code==='EEXIST') throw Error('E_BUSY');
    throw e;
  }
  const args=action==='undo'?['undo']:['change','-','--strict','--json',
    ...action==='preview'?['--diff']:['--apply',revision]];
  const r=spawnSync(resolve(cli),args,{cwd,stdio:'inherit',
    env:{...process.env,AHSARE_UNDO:'1',AHSARE_JIT:'0',AHSARE_PYTHON:'0'}});
  if(r.error) throw r.error;
  process.exitCode=r.status??1;
} catch(e) {
  console.error(JSON.stringify({error:e.message}));
  process.exitCode=1;
} finally {
  if(held) rmdirSync(lock);
}
