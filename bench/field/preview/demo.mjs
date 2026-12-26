// Exercise the packaged CLI on a temporary, deliberately ambiguous file.
import { strict as assert } from 'node:assert';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const cli = fileURLToPath(new URL(process.platform === 'win32' ? 'ahsare.exe' : 'ahsare', import.meta.url));
const tr = process.argv[2] === 'tr';
const root = mkdtempSync(join(tmpdir(), 'ahsare-field-'));
try {
  const name = 'shipping.py';
  const file = join(root, name);
  const original = 'def standard(total):\n    return total >= 500\n\ndef premium(total):\n    return total >= 500\n';
  const expected = original.replace('premium(total):\n    return total >= 500', 'premium(total):\n    return total >= 300');
  const run = (args, input = '') => execFileSync(cli, args, {
    cwd: root, input, encoding: 'utf8', timeout: 30000,
    env: { ...process.env, AHSARE_UNDO_DIR: join(root, '.undo'), AHSARE_UNDO: '1' },
  });
  const check = bytes => assert.equal(readFileSync(file, 'utf8'), bytes);
  writeFileSync(file, original);
  const report = tr ? 'premium için kargo eşiği hatalı' : 'Wrong premium shipping threshold';
  const view = run(['look', '--bytes', '200', '--issue', name], report);
  assert.ok(view.includes('def premium') && Buffer.byteLength(view) <= 200);
  const packed = run(['edit', '--pack', name], expected);
  check(original);
  assert.ok(packed.includes('= def premium(total):'));
  console.log(tr ? 'Onaylanan değişiklik için kısa komut' : 'Compact command for the approved change');
  console.log(packed.trimEnd());
  run(['edit'], packed);
  check(expected);
  run(['undo']);
  check(original);
  console.log(tr ? 'Uygulama ve geri alma bayt bayt doğrulandı.' : 'Verified apply and undo byte for byte.');
} finally {
  rmSync(root, { recursive: true, force: true });
}
