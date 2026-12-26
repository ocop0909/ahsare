// Run the same Ahsare gradient and update code through both interpreters.
// Only the matrix backend changes. Never accept a silent CPU fallback.
import {spawnSync} from 'node:child_process';
import assert from 'node:assert/strict';
import {resolve} from 'node:path';

const binary = resolve(process.argv[2]);
for (const flag of ['--native','--jit','--sandbox','--tool-pipe']) {
  const r = spawnSync(binary,['run','--gpu-matmul',flag,'examples/ai/scale_probe.ahs','8'],{encoding:'utf8'});
  assert.equal(r.status,1);
  assert.match(r.stderr,/--gpu-matmul requires a plain interpreted run/);
  assert.equal(r.stdout,'');
}
function probe(width, gpu) {
  const cmd = ['run','--interp','--no-return-value'];
  if (gpu) cmd.push('--gpu-matmul');
  const start = Date.now();
  const r = spawnSync(binary,[...cmd,'examples/ai/scale_probe.ahs',String(width)],{
    encoding:'utf8', env:{...process.env,AHSARE_PYTHON:'0',AHSARE_GPU_TRACE:'1'},timeout:180000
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
  assert.ok([result.before,result.after,result.norm,...result.grad].every(Number.isFinite));
  if (gpu) {
    console.log(r.stderr.trim());
    const count = Number(/gpu_products=(\d+)/.exec(r.stderr)?.[1]);
    const shapes = Array.from(r.stderr.matchAll(/gpu_shape=(\[.*?\])/g),m=>JSON.parse(m[1]).join('x'));
    assert.equal(shapes.length,count);
    // Each forward needs AB twice (before and after), backward needs
    // dC B^T and A^T dC. Check coverage by dimensions, including Q K^T.
    const expected = new Map();
    function requireShape(m,k,n) {
      const key = [m,k,n].join('x');
      expected.set(key,(expected.get(key)??0)+1);
    }
    function product(m,k,n) {
      requireShape(m,k,n);
      requireShape(m,k,n);
      requireShape(m,n,k);
      requireShape(k,m,n);
    }
    requireShape(13,17,11);
    product(5,21,width);
    product(5,width,21);
    for(let i=0;i<2;i++) {
      for(let j=0;j<2;j++) {
        for(let l=0;l<3;l++) product(5,width,width/2);
        for(let l=0;l<2;l++) {
          requireShape(5,width/2,5);
          requireShape(5,5,width/2);
        }
        product(5,5,width/2);
        product(5,width/2,width);
      }
      product(5,width,width*2);
      product(5,width*2,width);
    }
    // A second speculative interpreter can dispatch into the same device.
    // Count all 121 products exactly, including the single tile probe.
    assert.equal(count,[...expected.values()].reduce((a,b)=>a+b,0));
    for(const [key,total] of expected) {
      const actual = shapes.filter(shape=>shape===key).length;
      assert.equal(actual,total,key+' dispatched '+actual+' expected '+total);
    }
  }
  console.log(gpu?'gpu':'cpu',result.parameters,'parameters',ms,'ms',result.before,'->',result.after,'norm',result.norm);
  return result;
}
let available = true;
for (const width of [8,256,384,792]) {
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
