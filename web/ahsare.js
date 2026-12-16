// Loader for the Ahsare WebAssembly module (crates/ahsare-web). Works in browsers and in Node;
// it needs no network once it has the module's bytes, and the module imports nothing.
//
//   const ahsare = await loadAhsare(bytes);   // an ArrayBuffer or Uint8Array of ahsare_web.wasm
//   ahsare.run("for 1 to 3: it * it")         // {ok, stdout, error, return_value}
//   ahsare.check("print(nope)")               // the `ahsare check --json` report
//   ahsare.version()                          // {ahsare_version, check_report_version, engine}

export async function loadAhsare(bytes) {
  const { module, instance } = await WebAssembly.instantiate(bytes, {});
  return new Ahsare(instance.exports, module);
}

class Ahsare {
  constructor(exports, module) {
    this.ex = exports;
    this.module = module;
  }

  result(len) {
    const ptr = this.ex.ahsare_result_ptr();
    const text = new TextDecoder().decode(new Uint8Array(this.ex.memory.buffer, ptr, len));
    return JSON.parse(text);
  }

  call(name, source) {
    const ex = this.ex;
    const bytes = new TextEncoder().encode(source);
    const ptr = ex.ahsare_alloc(bytes.length);
    new Uint8Array(ex.memory.buffer, ptr, bytes.length).set(bytes);
    let len;
    try {
      len = ex[name](ptr, bytes.length);
    } catch (e) {
      // The module's own limits stop deep recursion with an ordinary error. If the host's
      // stack is smaller than every browser measured, the call ends here instead: report it
      // as an error of the program and go on with a new instance, since this one stopped
      // half way.
      if (!(e instanceof RangeError)) {
        ex.ahsare_free(ptr, bytes.length);
        throw e;
      }
      try {
        this.ex = new WebAssembly.Instance(this.module, {}).exports;
      } catch (_) {
        // A host that refuses to instantiate here keeps the old instance.
      }
      return { ok: false, stdout: "", return_value: null,
        error: "Runtime error: Evaluation nesting too deep for this browser's stack" };
    }
    try {
      return this.result(len);
    } finally {
      ex.ahsare_free(ptr, bytes.length);
    }
  }

  run(source) {
    return this.call("ahsare_run", source);
  }

  check(source) {
    return this.call("ahsare_check", source);
  }

  version() {
    return this.result(this.ex.ahsare_version());
  }
}
