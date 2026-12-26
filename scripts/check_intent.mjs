import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {realpathSync,mkdtempSync,mkdirSync,readFileSync,writeFileSync,rmSync} from 'node:fs';
import assert from 'node:assert/strict';
import {languageChecks} from './intent/check_language.mjs';
import {control} from './intent/check_suite.mjs';
import {projectChecks,groupChecks,dependentChecks,memoryChecks,cooperation,questions,diagnostics} from './intent/check_project.mjs';

const [command,out]=process.argv.slice(2);
if(command==='compare') {
  const reports=['linux','darwin','win32'].map(os=>JSON.parse(readFileSync(join(out,'intent-'+os+'.json'),'utf8')));
  // Baseline IDs include the absolute checkout path. They can change the
  // BPE length across hosts without changing any of the remembered facts.
  for(const r of reports) {
    const {full,delta,...stable}=r.memoryChecks;
    assert.ok(full>0&&delta>0&&delta<full);
    r.memoryChecks=stable;
  }
  for(const r of reports) assert.deepEqual(r,reports[0]);
  console.log('TR/EN intent decisions and model checks agree on Linux, Windows and macOS');
} else {
  const cli=resolve(command),dir=realpathSync(mkdtempSync(join(tmpdir(),'ahsare-bilingual-')));
  process.env.AHSARE_MEMORY_DIR=join(dir,'memory');
  process.env.AHSARE_INTENT_DIR=join(dir,'private');
  process.env.AHSARE_UNDO_DIR=join(dir,'undo');
  try {
    const report={};
    for(const fn of [languageChecks,control,questions,projectChecks,groupChecks,dependentChecks,memoryChecks,cooperation,diagnostics]) {
      const result=fn(cli,dir);
      report[fn.name]=result;
      console.log(fn.name,JSON.stringify(result.metrics??result));
    }
    if(out) {
      mkdirSync(out,{recursive:true});
      writeFileSync(join(out,'intent-'+process.platform+'.json'),JSON.stringify(report));
    }
  } finally {rmSync(dir,{recursive:true,force:true});}
}
