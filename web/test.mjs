// Offline test of the browser build: runs the WebAssembly module in Node and compares it with
// the desktop CLI on the same vectors. Needs no network: the module imports nothing.
//
//   node web/test.mjs target/web target/release/ahsare
//
// Vectors: the 28 benchmark tasks (stdout must equal expected.txt and the CLI's bytes), 1200
// floats through JSON (also read back by JavaScript), the invalid-JSON documents of the
// engine differential test, programs that stop with errors or nest to the limits, and the
// deduplication rule `ahsare rule dedup` emits, on its own cases.
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { loadAhsare } from "./ahsare.js";

const [webDir, cli] = process.argv.slice(2).map((p) => resolve(p));
if (!webDir || !cli) {
  console.error("usage: node web/test.mjs <target/web> <ahsare binary>");
  process.exit(2);
}
const root = resolve(new URL("..", import.meta.url).pathname);
const scratch = mkdtempSync(join(tmpdir(), "ahsare-web-"));
let failures = 0;
let checks = 0;

function fail(what, detail) {
  failures += 1;
  console.error(`FAIL ${what}\n${detail}\n`);
}

function cliRun(source) {
  const file = join(scratch, "main.ahs");
  writeFileSync(file, source);
  // AHSARE_NATIVE=0: the page is compared with the interpreter, not with a built program.
  const env = { ...process.env, AHSARE_NATIVE: "0" };
  const r = spawnSync(cli, ["run", "--no-return-value", file], { encoding: "utf8", env });
  return { ok: r.status === 0, stdout: r.stdout };
}

function same(what, source, ahsare) {
  checks += 1;
  const web = ahsare.run(source);
  const desk = cliRun(source);
  if (web.ok !== desk.ok || web.stdout !== desk.stdout) {
    fail(what, `web ${JSON.stringify(web)}\ncli ${JSON.stringify(desk)}\n${source}`);
  }
  return web;
}

const wasmBytes = readFileSync(join(webDir, "ahsare_web.wasm"));
const module = new WebAssembly.Module(wasmBytes);
if (WebAssembly.Module.imports(module).length !== 0) {
  fail("imports", "the module must import nothing, so it runs offline");
}
const ahsare = await loadAhsare(wasmBytes);
const cliVersion = execFileSync(cli, ["--version"], { encoding: "utf8" });
if (!cliVersion.includes(ahsare.version().ahsare_version)) {
  fail("version", `${cliVersion} vs ${JSON.stringify(ahsare.version())}`);
}

// 1. The benchmark tasks.
const normalize = (t) =>
  t.replace(/\r\n?/g, "\n").split("\n").map((l) => l.trimEnd()).join("\n").replace(/\n+$/, "") + "\n";
const tasksDir = join(root, "bench/tokens/tasks");
const tasks = readdirSync(tasksDir).sort();
for (const task of tasks) {
  const src = readFileSync(join(tasksDir, task, "main.ahs"), "utf8");
  const expected = readFileSync(join(tasksDir, task, "expected.txt"), "utf8");
  const web = same(`task ${task}`, src, ahsare);
  checks += 1;
  if (!web.ok || normalize(web.stdout) !== normalize(expected)) {
    fail(`task ${task} expected.txt`, web.stdout);
  }
}

// 2. Floats through JSON: random bit patterns and the awkward cases.
let state = 0x9e3779b97f4a7c15n;
const next = () => {
  state ^= (state << 13n) & 0xffffffffffffffffn;
  state ^= state >> 7n;
  state ^= (state << 17n) & 0xffffffffffffffffn;
  return state;
};
const view = new DataView(new ArrayBuffer(8));
const floats = [0, -0, 1e16, 1e15, 1.5e-7, 0.1, 5e-324, 1.7976931348623157e308, 2 ** 53, -(2 ** 63), 100, 1e21, 123456.789];
while (floats.length < 1200) {
  view.setBigUint64(0, next());
  const f = view.getFloat64(0);
  if (Number.isFinite(f)) floats.push(f);
}
const spell = (f) => (Object.is(f, -0) ? "-0.0" : String(f));
for (let i = 0; i < floats.length; i += 200) {
  const doc = "[" + floats.slice(i, i + 200).map(spell).join(", ") + "]";
  const web = same(`floats ${i}`, `print(json_encode(json_decode("${doc}")))\n`, ahsare);
  checks += 1;
  const back = JSON.parse(web.stdout);
  const want = floats.slice(i, i + 200);
  const bad = back.findIndex((v, j) => !Object.is(v, want[j]));
  if (back.length !== want.length || bad >= 0) fail(`floats ${i} read back`, `${back[bad]} vs ${want[bad]}`);
}

// 3. Invalid and damaged JSON: same message at the same byte as the desktop.
const docs = ["01", "1e", "1+2", "1.", "-", ".5", "[1,]", '{"a"}', '{"a":}', "[", "]", "nul", "tru", "1e400",
  "1 2", '{"a":1,}', "[1 2]", '"abc', '{"a":1}x', "", "-0", "9223372036854775808", "1e-400",
  "[".repeat(129) + "1" + "]".repeat(129), '{"a":1,"a":2}'];
const base = '{"items": [1, 2.5, -3e2, true, false, null, "x y"], "n": {"k": [0]}}';
const alphabet = '[]{}:,"0123456789-+.eE tfnalsru';
for (let i = 0; i < 200; i += 1) {
  const b = [...base];
  const at = Number(next() % BigInt(b.length));
  const c = alphabet[Number(next() % BigInt(alphabet.length))];
  [() => (b[at] = c), () => b.splice(at, 1), () => b.splice(at, 0, c)][Number(next() % 3n)]();
  docs.push(b.join(""));
}
const quoted = docs.map((d) => `'${d}'`).join(", ");
for (const fn of ["json_decode", "json_decode_exact"]) {
  same(`invalid json ${fn}`,
    `for d in [${quoted}]:\n    try:\n        print(json_encode(${fn}(d)))\n    except e:\n        print("E " + e)\n`,
    ahsare);
}

// 4. Errors, Unicode, and nesting to the limits (the module must not run out of stack).
const programs = [
  'print(1)\nprint(10 / 0)\n',
  'print(undefined_name)\n',
  'print("ışık İstanbul ß".upper(), "ÇĞÖ".lower())\n',
  'down(n) = 0 if n == 0 else 1 + down(n - 1)\nprint(down(60))\n',
  'down(n) = 0 if n == 0 else 1 + down(n - 1)\nprint(down(100))\n',
  'down(n) = 0 if n == 0 else 1 + down(n - 1)\nprint(down(190))\n',
  'fn fill(xs, n):\n    for i in 0..n: xs.push(i * i)\nys = []\nfill(ys, 5)\nprint(ys, "{2.0 / 3:.3f}|{7:05}|{"ab":>4}|", ys by -it)\n',
  `print(${"(".repeat(390)}1${")".repeat(390)})\n`,
  `print(${"(".repeat(1000)}1${")".repeat(1000)})\n`,
  'var xs = []\nfor i in 0..100000: xs.append(i)\nprint(len(xs))\n',
  'print(file_read("x.txt"))\n',
  'print(2.0 ** 0.3, 10.0 ** 1.5, 8.0 ** (1.0 / 3.0), 0.7 ** -2.25, 123.456 ** 0.789)\nprint(1e300 ** 1.05, 1e-300 ** 1.2, 2.0 ** -1075.5, 1.0 ** 123.456, 3.0 ** 1e-300)\nprint(1.0000000000000002 ** 1e18, (-1.0000000000000002) ** 1e17, 9.5 ** 2.5, 1e22 ** 0.1)\nprint(2.718281828459045 ** 3.141592653589793, 3.141592653589793 ** 2.718281828459045)\nprint(1.0000001 ** 12345678.9, 6.02e23 ** -0.75 * 1e18, 5e-324 ** 0.999 > 0.0, 2.0 ** -1074.5 == 5e-324)\nprint(1852058390409189.25, 1701110372269125.75, 4503599627370496.5, 1125899906842624.25)\nprint(562949953421312.125, 562949953421312.375, 0.1 + 0.2, 1e21, 1.5e-7)\n',
  'print(1.05 ** 10, 0.93 ** -179, 1.1 ** 3, 2.5 ** -7, 7.77 ** 25)\nprint(0.3 ** 40, 123.456 ** -12, (-1.5) ** 9, (-0.7) ** -11, 3.0 ** 646)\nprint(0.5 ** 2000, 2.0 ** -1074, 1e200 ** 2, 9.0 ** -0.5, 8.0 ** -0.5)\nprint(2.0 ** 0.5, 1e-300 ** 0.5, 12.0 ** -0.5, 10.0 ** -3, 2 ** -2.0)\nprint(3 ** 4.0, 1.0000001 ** 1000000, 0.999 ** -5000, 6.02e23 ** 3, 1.6e-19 ** -4)\nprint(24.991487 ** -0.5, 37.709521 ** -0.5, 1.3544 ** 39, 26.03 ** 0.5, 18.87 ** -0.5)\nprint(4.26 ** -0.5, 8.826 ** 0.5, 6.6 ** -0.5, 24.77 ** -44, 38.9 ** -34)\nprint(38.41 ** 51, 11.71 ** -0.5, 25.1 ** -0.5, 8.0358 ** -22, 14.58 ** 59)\n',
  'main():\n    print("from main")\n    return 3\n',
];
programs.forEach((p, i) => same(`program ${i}`, p, ahsare));

// 5. The checker sees what the desktop checker sees.
for (const p of programs) {
  checks += 1;
  const file = join(scratch, "main.ahs");
  writeFileSync(file, p);
  const r = spawnSync(cli, ["check", "--json", file], { encoding: "utf8" });
  const desk = JSON.parse(r.stdout);
  const web = ahsare.check(p);
  const key = (rep) => JSON.stringify([rep.ok, (rep.diagnostics || []).map((d) => [d.kind, d.line, d.message])]);
  if (key(desk) !== key(web)) fail(`check ${JSON.stringify(p.slice(0, 40))}`, `${key(web)}\n${key(desk)}`);
}

// 6. The deduplication rule from `ahsare rule dedup`: the same program and cases on the desktop
// and here, including events with no time, late events and events at the same time.
writeFileSync(join(scratch, "examples.json"), JSON.stringify({
  operation: "deduplicate", key: "event_id", clock: "event_time_ms", window_ms: 100,
  examples: [{ input: [0, 40, 160], output: [0, 160] }],
}));
let ruleCases = 0;
for (const [anchor, scope, late] of [["last_accepted", "per_key", "unresolved"], ["last_seen", "global", "drop"]]) {
  const decision = { operation: "deduplicate", key: "event_id", clock: "event_time_ms", window_ms: 100,
    boundary: "at_least", anchor, scope, late_event: late };
  writeFileSync(join(scratch, "decision.json"), JSON.stringify(decision));
  const emitted = join(scratch, `rule-${late}`);
  execFileSync(cli, ["rule", "dedup", join(scratch, "examples.json"), "--decision", join(scratch, "decision.json"),
    "--emit", emitted]);
  const program = readFileSync(join(emitted, "dedup.ahs"), "utf8");
  const { cases } = JSON.parse(readFileSync(join(emitted, "cases.json"), "utf8"));
  for (const c of cases) {
    const events = c.files["events.json"].trim();
    const src = program.replace('file_read("events.json")', `'${events}'`);
    const web = same(`rule ${late} ${c.name}`, src, ahsare);
    checks += 1;
    ruleCases += 1;
    const right = c.stdout !== undefined ? web.ok && web.stdout === c.stdout : !web.ok && web.error.includes(c.error);
    if (!right) fail(`rule ${late} ${c.name}`, `${JSON.stringify(web)}\nexpected ${JSON.stringify(c)}`);
  }
}

// 7. The single-file page carries exactly this module and loads nothing from the network.
checks += 1;
const page = readFileSync(join(webDir, "ahsare.html"), "utf8");
const embedded = /const EMBEDDED_WASM = "([A-Za-z0-9+/=]+)";/.exec(page);
if (!embedded || !Buffer.from(embedded[1], "base64").equals(wasmBytes)) fail("ahsare.html", "embedded module differs");
if (/https?:\/\/|\bimport\s*\{|<script[^>]+src=|<link[^>]+href=/.test(page)) {
  fail("ahsare.html", "the single-file page must not load anything");
}
if (!existsSync(join(webDir, "index.html"))) fail("index.html", "missing");

// 8. The browser build's own limits. A page cannot size its stack, so this build stops at 200
// calls and 1000 nested evaluations (the desktop: 1000 and 20000). Deep recursion must end
// with the limit's error, never with the host's stack overflow, and the module works on.
{
  const fresh = await loadAhsare(wasmBytes);
  const nested = (n) => `fn walk(n):\n    if n > 0:\n        for i in 0..1:\n            if i == 0:\n                while true:\n                    try:\n                        return 1 + (0 + (0 + (0 + (0 + walk(n - 1)))))\n                    except e:\n                        raise e\n    return 0\nprint(walk(${n}))\n`;
  for (const [source, ok, text] of [
    [nested(190), false, "Evaluation nesting too deep (limit is 1000)"],
    [nested(60), true, "60\n"],
    ['down(n) = 0 if n == 0 else 1 + down(n - 1)\nprint(down(250))\n', false, "Maximum call depth (200) exceeded calling `down`"],
    ['print(1 + 1)\n', true, "2\n"],
  ]) {
    checks += 1;
    const r = fresh.run(source);
    if (r.ok !== ok || !(ok ? r.stdout === text : r.error.includes(text))) fail("browser limits", `${JSON.stringify(r)}\n${source}`);
  }
}

// 9. An index too large for a 32-bit position is out of range here as on the desktop; it is
// never cut down to a small one (2^62 and 2^32 would both become 0).
for (const big of ["4611686018427387904", "4294967296", "4294967297"]) {
  const src = `model P(x)\nfn setx(v, r):\n    r.x = v\n    return v\nfn main_(n):\n    xs = [5, 6]\n    g = [[1, 2], [3, 4]]\n    ps = [P(1), P(2)]\n    a = (xs[n] else 8)\n    b = (g[n][0] else 8)\n    c = (g[0][n] else 8)\n    d = (setx(9, ps[n]) else 8)\n    print(a, b, c, d, ps)\nmain_(${big})\nys = [5, 6]\nh = [[1, 2]]\nn = ${big}\ne = (ys[n] else 8)\nf = (h[0][n] else 8)\nprint(e, f)\n`;
  const web = same(`wide index ${big}`, src, ahsare);
  checks += 1;
  if (!web.ok || web.stdout !== "8 8 8 8 [P { x: 1 }, P { x: 2 }]\n8 8\n") fail(`wide index ${big}`, JSON.stringify(web));
}

rmSync(scratch, { recursive: true, force: true });
console.log(`${checks} checks, ${failures} failures (${tasks.length} tasks, ${floats.length} floats, ${docs.length} JSON documents, ${ruleCases} rule cases)`);
process.exit(failures ? 1 : 0);
