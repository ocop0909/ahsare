// The harness transports a single Ahsare program and compares its output.
import { readFileSync, writeFileSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';

const samples = resolve('examples/ai');
const read = p => readFileSync(p, 'utf8');
if (process.argv[2] === 'compare') {
  const results = process.argv.slice(3).map(p => JSON.parse(read(p)));
  assert.equal(results.length, 3);
  for (const result of results) {
    assert.equal(result.classes.length, 100);
    assert.deepEqual(result.classes, results[0].classes);
    let delta = 0;
    for (const [layer, rows] of result.weights.entries()) {
      rows.forEach((row,i) => row.forEach((w,j) => {
        delta = Math.max(delta, Math.abs(w - results[0].weights[layer][i][j]));
      }));
    }
    console.log(result.platform, 'class agreement 100/100, max weight difference', delta);
    assert.ok(delta < 1e-6);
  }
  process.exit(0);
}
const cli = resolve(process.argv[2]);
const dir = mkdtempSync(join(tmpdir(), 'ahsare-'));
const run = (...args) => execFileSync(cli, ['run', '--interp', '--no-return-value', ...args], {
  cwd: samples, encoding: 'utf8', env: { ...process.env, PATH: '', AHSARE_PYTHON: '0' }
});
try {
  const record = JSON.parse(run('train.ahs','turkish.txt'));
  const source = read(join(samples,'network.ahs')) + '\n' +
    read(join(samples,'words.ahs')).split('fn load_model(')[0].replace('import "network"', '') +
    '\nfn main():\n    let weights = '+JSON.stringify(record.weights)+'\n' +
    '    let terms = '+JSON.stringify(record.terms)+'\n' +
    '    var classes = []\n    for i in 0..100:\n' +
    '        let x = encode(terms,terms[0][i%3],terms[1][i%4])\n' +
    '        x[i%len(x)] += float(i)/500.0\n' +
    '        classes.push(label_of(forward(weights,x)[1]))\n    print(json_encode(classes))\n';
  const file = join(dir,'compare.ahs');
  writeFileSync(file,source);
  const classes = JSON.parse(run(file));
  assert.equal(classes.length,100);
  mkdirSync('ai-results',{recursive:true});
  writeFileSync('ai-results/'+process.platform+'.json', JSON.stringify({
    platform:process.platform, classes, weights:record.weights
  }));
  if (process.argv[3]) {
    const loader = read('web/ahsare.js');
    const {loadAhsare} = await import('data:text/javascript;base64,'+Buffer.from(loader).toString('base64'));
    const bytes = readFileSync(process.argv[3]);
    const wasm = await loadAhsare(bytes);
    assert.deepEqual(WebAssembly.Module.imports(wasm.module), []);
    const result = wasm.run(source);
    assert.ok(result.ok, result.error);
    assert.deepEqual(JSON.parse(result.stdout),classes);
    console.log('Offline WASM matches the native interpreter on 100 predictions');
  }
} finally {
  rmSync(dir,{recursive:true,force:true});
}
