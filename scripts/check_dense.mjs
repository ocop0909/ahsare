// Run the same Ahsare gradient and update code through both interpreters.
// Only the matrix backend changes. Never accept a silent CPU fallback.
import {spawnSync} from 'node:child_process';
import assert from 'node:assert/strict';
import {resolve} from 'node:path';

const binary = resolve(process.argv[2]);
function probe(width, gpu) {
  const cmd = ['run','--interp','--no-return-value'];
  if (gpu) cmd.push('--gpu-matmul');
  const start = Date.now();
  const r = spawnSync(binary,[...cmd,'examples/ai/scale_probe.ahs',String(width)],{
    encoding:'utf8', env:{...process.env,AHSARE_PYTHON:'0'},timeout:180000
  });
  const ms = Date.now()-start;
  if (r.error) throw r.error;
  if (gpu && r.status && /E_GPU_INIT .*?(E_DEVICE_UNAVAILABLE|no compatible GPU adapter)/.test(r.stderr)) {
    assert.equal(r.stdout,'');
    console.log(r.stderr.trim());
    return null;
  }
  assert.equal(r.status,0,r.stderr.slice(0,2000));
  const result = JSON.parse(r.stdout);
  assert.equal(result.width,width);
  assert.equal(result.parameters,16*width*width+42*width);
  assert.ok(result.after<result.before && result.norm>0 && result.tile_error<1e-5);
  assert.equal(result.grad.length,44);
  if (gpu) {
    console.log(r.stderr.trim());
    const count = Number(/gpu_products=(\d+)/.exec(r.stderr)?.[1]);
    // 30 products in each forward, 60 in reverse, plus one tile probe.
    assert.equal(count,121);
  }
  console.log(gpu?'gpu':'cpu',result.parameters,'parameters',ms,'ms',result.before,'->',result.after,'norm',result.norm);
  return result;
}
let available = true;
for (const width of [8,256,384]) {
  const cpu = probe(width,false);
  if (!available) continue;
  const gpu = probe(width,true);
  if (!gpu) {
    assert.equal(width,8);
    available = false;
    continue;
  }
  const maxGrad = Math.max(...cpu.grad.map((g,i)=>Math.abs(g-gpu.grad[i])));
  const before = Math.abs(cpu.before-gpu.before);
  const after = Math.abs(cpu.after-gpu.after);
  const norm = Math.abs(cpu.norm-gpu.norm)/cpu.norm;
  console.log('gradient_max',maxGrad,'before_delta',before,'after_delta',after,'norm_relative',norm);
  assert.ok(maxGrad<1e-4 && before<1e-4 && after<1e-3 && norm<1e-4);
}
console.log('DENSE_GPU_TRAINING='+(available?'passed':'unavailable'));
