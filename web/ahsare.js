// Loader for the Ahsare WebAssembly module (crates/ahsare-web). Works in browsers and in Node;
// it needs no network once it has the module's bytes, and the module imports nothing.
//
//   const ahsare = await loadAhsare(bytes);   // an ArrayBuffer or Uint8Array of ahsare_web.wasm
//   ahsare.run("for 1 to 3: it * it")         // {ok, stdout, error, return_value}
//   ahsare.check("print(nope)")               // the `ahsare check --json` report
//   ahsare.version()                          // {ahsare_version, check_report_version, engine}

export async function loadAhsare(bytes) {
  const { instance } = await WebAssembly.instantiate(bytes, {});
  return new Ahsare(instance.exports);
}

class Ahsare {
  constructor(exports) {
    this.ex = exports;
  }

  result(len) {
    const ptr = this.ex.ahsare_result_ptr();
    const text = new TextDecoder().decode(new Uint8Array(this.ex.memory.buffer, ptr, len));
    return JSON.parse(text);
  }

  call(name, source) {
    const bytes = new TextEncoder().encode(source);
    const ptr = this.ex.ahsare_alloc(bytes.length);
    new Uint8Array(this.ex.memory.buffer, ptr, bytes.length).set(bytes);
    try {
      return this.result(this.ex[name](ptr, bytes.length));
    } finally {
      this.ex.ahsare_free(ptr, bytes.length);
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
