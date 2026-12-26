// Alternate the two orders. Include process startup, base hashing, model
// loading, training, serialization and writing to a new file in every run.
import {spawnSync} from 'node:child_process';
import {mkdtempSync,openSync,closeSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {performance} from 'node:perf_hooks';
import assert from 'node:assert/strict';

const [cli,base,data,epochs='5'] = process.argv.slice(2);
const program = fileURLToPath(new URL('./adapt.sh',import.meta.url));
const dir = mkdtempSync(join(tmpdir(),'ahsare-adapt-'));
function fit(index,cache) {
  const path = join(dir,index+'-'+cache);
  const fd = openSync(path,'wx');
  try {
    const start = performance.now();
    const r = spawnSync('bash',[program,resolve(cli),resolve(base),'fit',resolve(data),epochs,
      cache?'134217728':'0'],{stdio:['ignore',fd,'pipe'],encoding:'utf8'});
    const ms = performance.now()-start;
    if (r.error) throw r.error;
    assert.equal(r.status,0,r.stderr);
    return {ms,path};
  } finally {
    closeSync(fd);
  }
}
try {
  assert.ok(Number.isInteger(Number(epochs)) && Number(epochs)>=2);
  const baseline = readFileSync(fit('warm',false).path);
  assert.ok(baseline.equals(readFileSync(fit('warm',true).path)));
  const plain = [], cached = [];
  for(let i=0;i<5;i++) {
    for(const mode of (i%2?[true,false]:[false,true])) {
      const result = fit(i,mode);
      assert.ok(baseline.equals(readFileSync(result.path)),'changed patch');
      (mode?cached:plain).push(result.ms);
    }
  }
  const median = xs=>[...xs].sort((a,b)=>a-b)[2];
  console.log(JSON.stringify({epochs:Number(epochs),bytes:baseline.length,
    uncached_ms:plain,cached_ms:cached,uncached_median:median(plain),
    cached_median:median(cached),reduction:1-median(cached)/median(plain)}));
} finally {
  rmSync(dir,{recursive:true,force:true});
}
