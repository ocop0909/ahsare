use std::path::{Path, PathBuf};

use ahsare_lang::{
    compile_general_native, format_source, trace_source, AhsareInterpreter, SourceBundle, Value,
};
use ahsare_safetensors::{
    evaluate_fp32_vs_ahsq, quantize_safetensors_to_ahsq, quantize_sharded_safetensors_dir,
    write_demo_transformer_safetensors, AhsqModel, KvCache, KvPrecision, QuantizeOptions,
    Tokenizer, TransformerConfig, TransformerRunner, WeightBits,
};
use thiserror::Error;

/// CLI error type.
#[derive(Debug, Error)]
pub enum CliError {
    /// Filesystem or stdio I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Source-mapped Ahsare language diagnostic.
    #[error("{0}")]
    Diagnostic(String),

    /// Invalid CLI arguments or DSL/GPU/SafeTensors verification error.
    #[error("Error: {0}")]
    InvalidArgs(String),

    /// Requested input file does not exist.
    #[error("File not found: {0}")]
    FileNotFound(String),
}

/// Result alias for CLI command handlers.
pub type Result<T> = std::result::Result<T, CliError>;

/// What `ahsare --help` prints: enough to run a program and to find the rest. The whole list
/// is `ahsare help all`; a coding agent that asks for help pays for every line of it.
pub fn print_short_help() {
    println!(
        "ahsare {}   Run programs and inspect or change code

  ahsare look [--bytes N] PATH [NAME]   definitions and uses
  ahsare memory [save|find NAME|dna]   index and changes
  ahsare cost report FILE         paired token costs
  ahsare agent context @id:ID
  ahsare goal @id:ID FIELD>=N     preview a threshold
  ahsare change @id:ID REGION=>VALUE   check a return change
  ahsare never check              verify exclusions
  ahsare fill @id:ID              preview a checked draft completion
  ahsare choices FILE             checked expressions for a draft return ?
  ahsare context FILE FN [BYTES]   .ahs signature, contracts, rules and calls
  ahsare delta FILE FN TEST NEW    preview a threshold change, --apply REV writes
  ahsare edit < changes            edit many files at once, see 'ahsare edit'
  ahsare undo                      restore files from the last run

  ahsare job.ahs [args]            run Ahsare, see 'ahsare guide'
  ahsare job.py [args]             run Python, falling back to python3 if available
  ahsare py -                      read Python from stdin, or use py -c 'code'
  ahsare check FILE                check without running
  ahsare plan FILE                 preview file changes
  ahsare resume FILE               continue a failed run after a fix
  ahsare why FILE                  trace the last output or error

  ahsare skill                     quick start for coding agents
  ahsare help all                  every command and option",
        env!("CARGO_PKG_VERSION")
    );
}

/// Prints every command and option.
pub fn print_help() {
    println!(
        "ahsare {} - General-Purpose & 1.58-Bit AI Systems Language\n",
        env!("CARGO_PKG_VERSION")
    );
    println!("Usage:");
    println!(
        "  ahsare -c \"<program>\" [arguments]        Run a program given on the command line"
    );
    println!("  ahsare - [arguments]                     Run the program on standard input (`ahsare - <<'EOF'`)");
    println!("  ahsare py [-c \"<program>\" | - | <file>] [arguments]\n                                           The same by Python's rules, as `python3` is called:\n                                           `7 / 2` is 3.5, `print` writes `True` and `['a']`");
    println!("  ahsare <file.ahs|file.py> [arguments]    The same as `ahsare run <file>`");
    println!("  ahsare plan [--commands] [--json] <file | -c \"..\" | - | py ..>\n                                           Run a program without touching a file: shows what it\n                                           would create, change and remove, line by line");
    println!("  ahsare apply [N]                         Carry out the last plan (or plan N), if the files are still as they were");
    println!("  ahsare do [--in DIR] <command>...          Run any command (rm, git, npm) so that `ahsare undo` takes back what it did to the project's files");
    println!("  ahsare guard claude [--user] [--off]      Make every command and edit of Claude Code in this project one that `ahsare undo` takes back");
    println!("  ahsare slim [FILE] [--write]              Move the long notes of CLAUDE.md or AGENTS.md to files the agent opens when it needs them, one line of each left behind");
    println!("  ahsare look [FILE | DIR | -]..            Say in few lines what a folder, a table, a JSON file or a log holds: every column or key\n                                           with its kinds, ranges and counts, the odd rows with their places; short files whole");
    println!("  ahsare look [DIR].. NAME.. | \"some words\"   The definitions of these names whole and every line that uses them; the functions nearest to the words");
    println!("  ahsare memory [save|find NAME] [--json] [--bytes N]   Project baseline, changes or current locations");
    println!("  ahsare memory cases | test | forget CASE   List, replay or remove a saved regression case");
    println!("  ahsare memory impact @FN                  Show transitive callers across local imports");
    println!("  ahsare agent dna|context|note|failed|history|forget|handoff|resume|cost   Agent context and session memory");
    println!("  ahsare agent meter|preview|ask|repair|grammar|select|merge   Review checked change requests");
    println!("  ahsare tokens cl100k_base|o200k_base < text     Native BPE counts");
    println!("  ahsare local show|test|count|nearest|edges|overlap|gap|implies @id:ID ...");
    println!("  ahsare local set|scale|ceil|floor|clamp|tighten|relax|align|offset|swap TARGET ...");
    println!("  ahsare local allow|deny TARGET RANGE | batch ROW... | say REQUEST... [--apply REV]");
    println!("  ahsare intent adjust QUERY +N|-N|=N [--strict] [--save]");
    println!("  ahsare intent mask | pick NAME=INTEGER [--strict] [--save]");
    println!("  ahsare intent find QUERY | manual [QUERY...] | solve QUERY GOAL [--save] [--strict]");
    println!("  ahsare intent suggest QUERY FIELD A..B VALUE | contrast LEFT RIGHT | run TARGET INPUT");
    println!("  ahsare intent shadow FILE TARGET INPUT... | risk FILE | shrink FILE | join FILE FILE... [--save]");
    println!("  ahsare intent library TARGET LABEL | complete FILE [--apply REV]");
    println!("  ahsare agent term @id:ID UNIT LABEL... | terms | unterm @id:ID");
    println!("  ahsare agent rank QUERY | understand REQUEST | relay REF");
    println!("  ahsare agent brief REF MODEL | retry REF ANSWER | economy MODEL");
    println!("  ahsare agent sync LABEL TARGET [--known REF] | budget TASK [CAP] | choose MODEL ID SPEC... --learn");
    println!("  ahsare agent judge TRIAL ANSWER EXPECTED | add --task TASK to budget agent operations");
    println!("  ahsare goal @id:ID 'FIELD>=N' [--repair | --strict] [--tests] [--diff] [--save | --apply REV]");
    println!("  ahsare behavior tests|versions|record|replay|compare|origin @id:ID [NAME ...]");
    println!("  ahsare team list | assign OWNER @id:ID ... | release OWNER @id:ID ...");
    println!("  ahsare migrate PLAN.json DATA.json [--apply REV]");
    println!("  ahsare mcp --allow-apply REV    allow one saved revision with AHSARE_MCP_ROOT set");
    println!("  ahsare agent native context|preview|grammar|pack @id:ID ...");
    println!("  ahsare agent define KEY SPEC | encode SPEC | expand ~KEY");
    println!("  ahsare agent estimate|choose MODEL @id:ID SPEC ... | outcome MODEL METHOD pass|fail IN OUT");
    println!("  ahsare change @id:ID REGION=>VALUE | FILE | -  [--strict] [--diff] [--json] [--bytes N] [--save | --apply REV]");
    println!("  ahsare change --show REV | --apply REV | --forget REV   Reuse a saved change request");
    println!("  ahsare never check|list|redundant [@id:ID] [--json] [--bytes N]   Inspect ahsare.never");
    println!("  ahsare never gaps|suggest|examples|table|require @id:ID   Inspect coverage and extract rules");
    println!("  ahsare never probe @id:ID INPUTS   Show the result and matching exclusions");
    println!("  ahsare compare @id:OLD @id:NEW [--preserve POLICY]   Prove equal returns or a specified difference");
    println!("  ahsare fill @id:ID [--from @id:OLD] [--infer|--range] [--table ROWS] [--case INPUTS=>BOOL] [--apply REV]   Check or write a unique completion");
    println!("  ahsare choices FILE|-|@id:ID [--infer|--range] [--table ROWS] [--case INPUTS=>BOOL] [--schema] [--bytes N]   Checked returns or synthesize a rule from examples");
    println!("  ahsare choices @id:SHIP --infer --table 'total;299=>false;300=>true'");
    println!("  ahsare context @id:F82 [BYTES]            Use # @id F82 directly above a function for a stable address");
    println!("  ahsare context @FN [BYTES]                Locate a unique .ahs function in the project and show its checked context");
    println!("  ahsare cost report FILE|- [--json]        Compare paired editing trials, including failed attempts");
    println!("  ahsare look [--bytes N] --issue FILE     Rank source excerpts for a report read from stdin");
    println!("  ahsare look --bytes N [--from LINE] ...   Limit output to N bytes and resume at the indicated report line");
    println!("  ahsare delta @FN TEST NEW [--preserve POLICY] [--apply REV]   Change a unique .ahs function by name");
    println!("    --caller @id:ID POLICY   Check a direct or transitive caller. Apply with the preview revision");
    println!("    --remember               Save a failed @id preview as a regression case");
    println!("    --preserve 'premium=true,amount=300..499=>true' or 'same'   Require exact return behavior");
    println!("  ahsare context FILE FN [BYTES]            Checked signature, contracts and direct neighbours (default 1024 bytes)");
    println!("  ahsare delta FILE FN 'amount>=500' 300 [--apply REV]   Preview or apply one integer threshold change");
    println!("  ahsare edit --pack FILE < after           Emit a checked edit without modifying the source");
    println!("  ahsare edit [FILE [NAME]] < changes       Change many files in one call: `s/old/new/`, `- old line`, `+ new line` under `@ FILE NAME`; what fits is\n                                           done, the rest is named, and so are the callers of a function that takes other arguments now");
    println!("  ahsare undo [N] [--force]                Take back what the last run (or run N) did to files; `ahsare redo` puts it back");
    println!("  ahsare resume [N] <file | -c \"..\" | - | py ..>\n                                           Go on with a run that failed, the program mended: the commands\n                                           and changes it had done are not done again");
    println!("  ahsare why [--of <text>] [--all] [--commands] <file | -c \"..\" | - | py ..>\n                                           Where the last line of output (or the one that holds the text), or the\n                                           error, came from: the lines and values that led to it; touches no file");
    println!("  ahsare atomic <file | -c \"..\" | - | py ..>\n                                           Run a program; if it fails, its changes to files are taken back");
    println!("  (a .py program that uses what Ahsare lacks is run by python3; AHSARE_PYTHON=0: an error instead)");
    println!("  ahsare history [N | clear]               The runs that changed files, newest first (AHSARE_UNDO=0: keep none)");
    println!("  ahsare run [--jit|--require-jit] [--no-return-value] <file.ahs>\n                                           Execute an Ahsare program");
    println!("  ahsare run <file.ahs> [arguments] [-- arguments]\n                                           What follows the file is the program's own command line\n                                           (`sys.argv`); its standard input is `input()` and `sys.stdin`");
    println!(
        "                                           A program that runs for a while is built in the background (C through\n                                           clang) and kept; from then on the built program answers, with the same\n                                           output. Without clang, and for a program that cannot be built or writes\n                                           files, the interpreter answers. An error is always the interpreter's report.\n                                           --interp: the interpreter only. AHSARE_NATIVE=0 does the same for every run.\n                                           --native: build now if needed, then run the built program and nothing else."
    );
    println!(
        "                                           --jit: compile integer/bool programs to machine code in memory\n                                           (Cranelift, no clang); other programs run on the interpreter.\n                                           --require-jit: fail instead of falling back.\n                                           --no-return-value: omit the `Return value:` line.\n                                           --no-contracts: leave the `requires` / `ensures` lines unchecked.\n                                           --all-checks: also check the lines `ahsare prove` proves (they are left\n                                           out by default: a proved line cannot fail).
                                           --caught: also report, on stderr, the runtime errors a `try` took.\n                                           AHSARE_JIT_TIMING=1 prints compile and run time to stderr"
    );
    println!("  ahsare run --tools <config.json> [--sandbox] [--plan <file>|--apply <file>] [--writes allow|plan|deny] <file.ahs>\n                                           Run a tool script: `tool(\"server.name\", {{..}})` calls the tools of the\n                                           MCP servers in the tools file. Calls are checked against the tools\n                                           before anything runs. Tools that change something are only planned\n                                           (`--plan` writes the plan, `--apply` carries out exactly that plan).\n                                           --sandbox: no file built-ins and no imports\n                                           --record <tape>: also write every call and its answer to a file\n                                           --replay <tape>: answer from that file; without `--tools` no server\n                                           is started, with it only the calls the tape lacks go out");
    println!("  ahsare tools [<config.json>] [words...]  List the tools as one-line signatures (`--guide`: how to write a tool script)");
    println!("  ahsare mcp --tools <config.json>         MCP gateway: two tools (ahsare_tools, ahsare_run) in place of every tool behind it");
    println!(
        "  ahsare check <file.ahs> [--json]         Verify types, units, secrets, and capabilities\n                                           (--json: static report for tools, program not run;\n                                           --native: also analyse native compilation;\n                                           --max-errors N: independent errors listed (3);\n                                           --since old.json: only the change since that full report;
                                           --save-report new.json: also save the full report)\n  ahsare profile                           Print the execution limits every engine enforces\n  ahsare guide                             Print the one-page language reference (for people and models)\n  ahsare skill [language|proving|errors]            Print the skill page for coding agents (working order, what `prove`\n                                           says and what to do then); `--install <dir>` writes it as an Agent\n                                           Skills folder, for example `ahsare skill --install .claude/skills`"
    );
    println!(
        "  ahsare test <file.ahs> [--json] [--seed N] [--calls N]\n                                           Run the `example` lines, then look for input that breaks a\n                                           function with `requires` / `ensures` lines (a counterexample)"
    );
    println!(
        "  ahsare prove <file.ahs> [--json] [--strict] [--faults] [--fix] [--seed N] [--calls N]\n                                           Prove the `requires` / `ensures` lines and the loop lines\n                                           (`invariant`, `decreases`) of every function for every input, or\n                                           print the call that breaks one. What is neither proved nor broken\n                                           is tested as `ahsare test` does and reported as open\n                                           (--strict: exit status 1 for an open function too)\n                                           --faults: plant small faults in every proved function, one at a\n                                           time, and list those no line notices, with a call that shows\n                                           the difference\n                                           --fix: the same, and write the `example` line that notices\n                                           each such fault into the file"
    );
    println!(
        "  ahsare build <file.ahs> -o <out>         Compile to standalone native binary (-O3 -g)\n                                           (--no-contracts: without the contract checks;\n                                           --all-checks: keep the checks of proved lines)"
    );
    println!(
        "  ahsare trace <file.ahs>                  Execute with call-tree & microsecond profiling"
    );
    println!(
        "  ahsare fmt <file.ahs> [--write]          Format Ahsare source code (stdout or in-place)"
    );
    println!("  ahsare repl                              Launch interactive Ahsare REPL");
    println!("  ahsare cache [clear]                     Show (or empty) the built programs `ahsare run` keeps");
    println!();
    println!("AI Kernel & Matrix Compute:");
    println!("  ahsare run --gpu-matmul FILE     Use hardware GPU f32 matrix products");
    println!("  ahsare kernel-check <file.ahs>           Verify 3-line AI-DSL kernel shapes (alias: ai-check)");
    println!("  ahsare gpu-emit <file.ahs> --target wgsl|cuda [-o out]");
    println!(
        "                                           Emit WebGPU WGSL or CUDA .cu compute kernel"
    );
    println!("  ahsare gpu-bench [--batch N] [--dim N] [--hidden N] [--require-gpu]");
    println!(
        "                                           Run WebGPU (wgpu) 1.58-bit compute benchmark and verify GPU numerics"
    );
    println!("                                           Default mode permits software adapters. --require-gpu or");
    println!("                                           AHSARE_REQUIRE_GPU=1 requires an integrated or discrete GPU");
    println!("  ahsare sysinfo                           Inspect host CPU SIMD, wgpu GPU, and C99 capabilities");
    println!("  ahsare infer [--demo|<model.ahsq>] [--tokens N] [--group-size G] [--allow-inferred-config] [--kv f32|int8] [--no-mmap] [--int8-embeddings]");
    println!("                                           Run end-to-end Transformer inference & FP32 vs .ahsq eval");
    println!("  ahsare infer <model.ahsq> --tokenizer <tokenizer.json> --prompt \"text\" [--tokens N] [--kv f32|int8]");
    println!("                                           Text in, text out: encode the prompt with a Hugging Face BPE");
    println!("                                           tokenizer.json, generate greedily, print IDs and decoded text");
    println!("  ahsare tokenize <tokenizer.json> \"text\" [--no-special]");
    println!("                                           Print the token IDs of a text and the decoded round trip");
    println!("  ahsare quantize <file.safetensors|dir|index.json|--demo> [-o <out.ahsq>] [--bits 1.58|4|8] [--group-size N] [--preserve-sensitive] [--int8-embeddings]");
    println!("                                           Quantize single or sharded SafeTensors to .ahsq: 1.58-bit ternary (default),");
    println!("                                           or 4/8-bit integers with one scale per group (default 32 columns)");
    println!("  ahsare quantize <hf_dir> [-o <out.ahsq>] [--group-size N] [--int8-embeddings]");
    println!("                                           Hugging Face Llama/Mistral directory (config.json + model.safetensors");
    println!("                                           or model.safetensors.index.json): transposes to this layout, fixes the");
    println!("                                           RoPE convention, embeds the config; embeddings/LM head/norms stay full precision");
    println!("  ahsare inspect <model.ahsq>              Inspect a checksum-verified .ahsq quantized model");
    println!("  ahsare bench [--batch N] [--dim N] [--hidden N] [--rank N] [--iters N]");
    println!("                                           Run CPU T-MAC SIMD vs Dense/Sparse/LowRank suite");
    println!("  ahsare mcp                               Start stdio MCP JSON-RPC 2.0 server");
    println!("  ahsare pkg init [dir] [--name N]         Create an ahsare.toml package manifest");
    println!("  ahsare pkg add <name> --path <dir> [--version V] [--in dir]");
    println!(
        "                                           Add a local dependency (imported as \"@name\")"
    );
    println!("  ahsare pkg tree [dir] | pkg lock [dir]   Show dependencies / write ahsare.lock (content hashes)");
    println!("  ahsare rule dedup <examples.json>        Deduplication rule from examples: the candidate rules,\n                                           the shortest input that settles each open decision and\n                                           a draft decision (--decision d.json checks one,\n                                           --emit DIR writes dedup.ahs, cases.json, decision.json\n                                           and EXPLANATION.md)");
    println!("  ahsare verify <file.ahs> --cases c.json   Check, then run every case in a fresh directory and\n                                           compare stdout, stderr and exit code; one JSON record,\n                                           exit 0 only when every case passed (--engine\n                                           interpreter|native, --timeout-ms N, --since old.json,\n                                           --save-report new.json)");
    println!("  ahsare version [--json]                  Print version information (--json: version, commit,\n                                           report versions, engines and limits)");
}

/// `ahsare <version> (commit <hash>)`; the hash comes from `build.rs` (`unknown` outside git).
pub(crate) fn version_line() -> String {
    format!(
        "ahsare {} (commit {})",
        env!("CARGO_PKG_VERSION"),
        env!("AHSARE_GIT_COMMIT")
    )
}

/// Prints the CLI version banner.
pub fn print_version() {
    println!("{}", version_line());
}

/// `ahsare version --json`: the build's capabilities (version, commit, report versions,
/// engines, limits), the same object the MCP tool `ahsare_capabilities` returns.
pub fn print_capabilities() {
    let caps = ahsare_lang::capabilities(env!("AHSARE_GIT_COMMIT"));
    println!(
        "{}",
        serde_json::to_string_pretty(&caps).expect("JSON values serialize")
    );
}

fn read_source_file(file_path: &str) -> Result<String> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    // A file whose name ends in `.py` is read by Python's rules (docs/DESIGN_V25.md).
    Ok(ahsare_lang::source_for_path(
        path,
        std::fs::read_to_string(path)?,
    ))
}

/// A program that is no file: the name it goes by (`-c`, `<stdin>`) and its text.
static INLINE: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();

/// Gives [`load_program`] the text of `ahsare -c "..."` or of standard input. With `python`
/// it is read by Python's rules, as a file named `.py` is.
pub(crate) fn set_inline_program(name: &str, text: String, python: bool) {
    let text = if python {
        ahsare_lang::source_for_path(Path::new("inline.py"), text)
    } else {
        text
    };
    let _ = INLINE.set((name.to_string(), text));
}

/// The text of the program `file_path` names, as it is read (empty when it cannot be).
pub(crate) fn source_text(file_path: &str) -> String {
    match INLINE.get().filter(|(name, _)| name == file_path) {
        Some((_, text)) => text.clone(),
        None => read_source_file(file_path).unwrap_or_default(),
    }
}

/// Loads a program file together with the modules it imports (`import "x.ahs"`).
pub(crate) fn load_program(file_path: &str) -> Result<SourceBundle> {
    if let Some((_, text)) = INLINE.get().filter(|(name, _)| name == file_path) {
        return ahsare_lang::load_bundle_text(file_path, text.clone())
            .map_err(|e| CliError::Diagnostic(e.format_diagnostic()));
    }
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    ahsare_lang::load_bundle(path).map_err(|e| CliError::Diagnostic(e.format_diagnostic()))
}

pub(crate) fn format_observable_value(val: &Value) -> String {
    if val.contains_secret() {
        "<secret>".to_string()
    } else {
        val.to_string()
    }
}

fn format_opt_metric(val: Option<f64>) -> String {
    match val {
        Some(v) => format!("{v:.6}"),
        None => "N/A".to_string(),
    }
}

/// Runs static type, unit, secret-taint, and capability checks on an Ahsare source file.
pub fn cmd_check(file_path: &str) -> Result<()> {
    let bundle = load_program(file_path)?;
    let source = bundle.source.as_str();
    let interp = AhsareInterpreter::check_only(source).map_err(|e| {
        // A broken contract line is the one checker error whose message does not carry its
        // line; every other diagnostic of this command stays as it was.
        let line = match &e {
            ahsare_lang::LangError::RuntimeError(m) if m.starts_with("Requirement not met") => {
                ahsare_lang::last_error_line()
            }
            _ => None,
        };
        if plain_errors() {
            return CliError::Diagnostic(bundle.format_diagnostic_at(&e, line));
        }
        let line = line.or_else(ahsare_lang::last_error_line);
        let mut text = bundle.format_repair(&e, line, ahsare_lang::last_fault().as_ref());
        for (line, message, help) in ahsare_lang::warnings(source) {
            let (file, local) = bundle.locate(line);
            text.push_str(&format!(
                "\nwarning: {message}\n  --> {file}:{local}\n   = help: {help}"
            ));
        }
        CliError::Diagnostic(text)
    })?;
    let sem_hex = interp.semantic_hash().to_hex();
    let module = interp.lower_to_binary_ast("check_mod");

    println!("Check passed for '{file_path}'");
    println!("  Semantic Hash: 0x{sem_hex}");
    println!("  Functions: {}", module.functions.len());
    // Likely mistakes that are no errors, the same ones `--json` lists as warnings.
    let listed = if plain_errors() {
        Vec::new()
    } else {
        ahsare_lang::warnings(source)
    };
    for (line, message, help) in listed {
        let (file, local) = bundle.locate(line);
        println!("warning: {message}\n  --> {file}:{local}\n   = help: {help}");
    }
    Ok(())
}

/// `ahsare test`: runs the program's `example` lines and looks for a counterexample of every
/// function with `requires` or `ensures` lines (see [`ahsare_lang::test_source`]). The report
/// goes to stdout; the exit status is 1 when something failed or the program did not start.
pub fn cmd_test(file_path: &str, opts: &ahsare_lang::TestOptions, json: bool) -> Result<()> {
    let bundle = load_program(file_path)?;
    let mut report = ahsare_lang::test_source(&bundle.source, opts);
    report.relocate(&bundle);
    if json {
        let mut out = report.to_json();
        out["file"] = serde_json::json!(file_path);
        if let Some((e, line)) = &report.error {
            let (file, local) = line.map_or((bundle.entry(), 0), |l| bundle.locate(l));
            out["error"] = serde_json::json!({
                "message": bundle.format_diagnostic_at(e, *line).lines().next().unwrap_or_default(),
                "file": file,
                "line": local,
            });
        }
        let text = serde_json::to_string_pretty(&out)
            .map_err(|e| CliError::InvalidArgs(format!("cannot encode the test report: {e}")))?;
        println!("{text}");
        if !report.ok() {
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some((e, line)) = &report.error {
        return Err(CliError::Diagnostic(bundle.format_diagnostic_at(e, *line)));
    }
    print!("{}", report.to_text());
    if !report.ok() {
        std::process::exit(1);
    }
    Ok(())
}

/// The pages of the skill folder (`skills/ahsare`, in the Agent Skills layout): the page a
/// model reads when it works on Ahsare, and its two references.
const SKILL_PAGES: &[(&str, &str, &str)] = &[
    (
        "",
        "SKILL.md",
        include_str!("../../../skills/ahsare/SKILL.md"),
    ),
    (
        "language",
        "references/language.md",
        include_str!("../../../skills/ahsare/references/language.md"),
    ),
    (
        "proving",
        "references/proving.md",
        include_str!("../../../skills/ahsare/references/proving.md"),
    ),
    (
        "errors",
        "references/errors.md",
        include_str!("../../../skills/ahsare/references/errors.md"),
    ),
];

/// `ahsare skill`: prints the short skill page for models; `ahsare skill language`, `proving`
/// and `errors` print its references; `ahsare skill --install <dir>` writes the
/// folder `<dir>/ahsare` (for example `.claude/skills`), replacing an older copy.
pub fn cmd_skill(args: &[String]) -> Result<()> {
    match args {
        [] => {
            print!("{}", SKILL_PAGES[0].2);
            Ok(())
        }
        [flag, dir] if flag == "--install" => {
            let root = Path::new(dir).join("ahsare");
            for (_, file, text) in SKILL_PAGES {
                let path = root.join(file);
                let written = path
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::write(&path, text));
                if let Err(e) = written {
                    eprintln!("Error: cannot write {}: {e}", path.display());
                    std::process::exit(1);
                }
                println!("{}", path.display());
            }
            Ok(())
        }
        [name] if SKILL_PAGES.iter().any(|p| p.0 == name) => {
            let page = SKILL_PAGES
                .iter()
                .find(|p| p.0 == name)
                .expect("just found");
            print!("{}", page.2);
            Ok(())
        }
        _ => {
            eprintln!(
                "Usage: ahsare skill [language|proving|errors] | ahsare skill --install <dir>"
            );
            std::process::exit(1);
        }
    }
}

/// `ahsare prove`: proves the contract and loop lines of every function for every input,
/// or shows the input that breaks one (see [`ahsare_lang::prove_source`]). What is neither
/// proved nor broken is tested as `ahsare test` does. The report goes to stdout; the exit
/// status is 1 when something failed or the program did not start, and with `strict` also
/// when a function is left open.
/// What `ahsare prove --fix` leaves: the program as the file holds it, its report, and the
/// `example` lines that were added, as `(function, condition)`.
type Fixed = (
    ahsare_lang::SourceBundle,
    ahsare_lang::ProveReport,
    Vec<(String, String)>,
);

/// `ahsare prove --fix`: writes into the file an `example` line for every planted fault that
/// no line notices and a call shows, proves the new text, and takes out again any added line
/// that does not hold for the function as written. Gives the bundle and report of what the
/// file holds in the end, and the lines that stayed, as `(function, condition)`.
fn add_example_lines(
    file_path: &str,
    opts: &ahsare_lang::ProveOptions,
    bundle: ahsare_lang::SourceBundle,
    report: ahsare_lang::ProveReport,
) -> Result<Fixed> {
    if report.error.is_some() {
        return Ok((bundle, report, Vec::new()));
    }
    let original = std::fs::read_to_string(file_path)?;
    let (mut text, mut added) = ahsare_lang::with_example_lines(&original, &report);
    if added.is_empty() {
        return Ok((bundle, report, added));
    }
    let prove = |text: &str| -> Result<(ahsare_lang::SourceBundle, ahsare_lang::ProveReport)> {
        std::fs::write(file_path, text)?;
        let bundle = load_program(file_path)?;
        let mut report = ahsare_lang::prove_source(&bundle.source, opts);
        report.relocate(&bundle);
        Ok((bundle, report))
    };
    for _ in 0..2 {
        let (new_bundle, new_report) = match prove(&text) {
            Ok(done) if done.1.error.is_none() => done,
            // The file is left as it was when the new text does not load or start.
            _ => {
                std::fs::write(file_path, &original)?;
                return Ok((bundle, report, Vec::new()));
            }
        };
        let wrong: Vec<String> = new_report
            .examples
            .iter()
            .filter(|e| !e.ok && e.file.is_none())
            .map(|e| e.text.clone())
            .filter(|t| added.iter().any(|(_, a)| a == t))
            .collect();
        if wrong.is_empty() {
            return Ok((new_bundle, new_report, added));
        }
        let is_wrong = |line: &str| {
            let line = line.trim();
            wrong.iter().any(|w| {
                line.strip_prefix("example ") == Some(w) || line.strip_prefix("örnek ") == Some(w)
            })
        };
        let mut kept: String = text
            .lines()
            .filter(|l| !is_wrong(l))
            .collect::<Vec<_>>()
            .join("\n");
        if text.ends_with('\n') {
            kept.push('\n');
        }
        text = kept;
        added.retain(|(_, a)| !wrong.contains(a));
    }
    // Still not settled after a second pass: nothing is added.
    std::fs::write(file_path, &original)?;
    Ok((bundle, report, Vec::new()))
}

pub fn cmd_prove(
    file_path: &str,
    opts: &ahsare_lang::ProveOptions,
    json: bool,
    strict: bool,
    fix: bool,
) -> Result<()> {
    let bundle = load_program(file_path)?;
    let mut report = ahsare_lang::prove_source(&bundle.source, opts);
    report.relocate(&bundle);
    let (bundle, report, added) = if fix {
        add_example_lines(file_path, opts, bundle, report)?
    } else {
        (bundle, report, Vec::new())
    };
    let passed = report.ok() && !(strict && report.open() > 0);
    if json {
        let mut out = report.to_json();
        out["file"] = serde_json::json!(file_path);
        if fix {
            out["examples_added"] = added
                .iter()
                .map(|(function, example)| serde_json::json!({ "function": function, "example": example }))
                .collect();
        }
        if let Some((e, line)) = &report.error {
            let (file, local) = line.map_or((bundle.entry(), 0), |l| bundle.locate(l));
            out["error"] = serde_json::json!({
                "message": bundle.format_diagnostic_at(e, *line).lines().next().unwrap_or_default(),
                "file": file,
                "line": local,
            });
        }
        let text = serde_json::to_string_pretty(&out)
            .map_err(|e| CliError::InvalidArgs(format!("cannot encode the prove report: {e}")))?;
        println!("{text}");
        if !passed {
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some((e, line)) = &report.error {
        return Err(CliError::Diagnostic(bundle.format_diagnostic_at(e, *line)));
    }
    print!("{}", report.to_text());
    if fix {
        match added.len() {
            0 => println!("no `example` line to add"),
            n => {
                println!(
                    "added {n} `example` line{} to {file_path}:",
                    if n == 1 { "" } else { "s" }
                );
                for (function, example) in &added {
                    println!("  {function}: example {example}");
                }
            }
        }
    }
    if !passed {
        std::process::exit(1);
    }
    Ok(())
}

/// Options of `ahsare check --json`.
#[derive(Clone, Debug)]
pub struct CheckJsonOptions {
    /// `--native`: also analyse native compilation (runs the code generators).
    pub native: bool,
    /// `--max-errors N`: independent errors listed (default 3).
    pub max_errors: usize,
    /// `--since old.json`: print only what changed since that earlier full report.
    pub since: Option<String>,
    /// `--save-report new.json`: also write the full report there, so the next `--since` has a
    /// full report to compare with even when stdout shows only the diff.
    pub save_report: Option<String>,
}

impl Default for CheckJsonOptions {
    fn default() -> Self {
        Self {
            native: false,
            max_errors: 3,
            since: None,
            save_report: None,
        }
    }
}

/// `ahsare check --json`: static check report on stdout (the program is not executed). Exits
/// with an error when the report has diagnostics, after printing it. A quick check does no
/// code generation; `--native` adds the native-compilation analysis. With `--since old.json`
/// only the change since that full report is printed; a diff, another file's report or an
/// older report shape is refused. `--save-report` writes the full report of this same analysis
/// to a file, so one run gives both the diff and the next baseline.
pub fn cmd_check_json(file_path: &str, opts: &CheckJsonOptions) -> Result<()> {
    if !Path::new(file_path).exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let lang_opts = ahsare_lang::CheckOptions {
        native: opts.native,
        max_errors: opts.max_errors,
    };
    if let Some(path) = &opts.save_report {
        if same_file(path, file_path) {
            return Err(CliError::InvalidArgs(format!(
                "--save-report '{path}' is the program itself; choose another file"
            )));
        }
    }
    let report = ahsare_lang::check_report_file_with(Path::new(file_path), &lang_opts);
    // The baseline as read, so that overwriting it can make sure nobody replaced it meanwhile.
    let mut baseline: Option<(String, Vec<u8>)> = None;
    let shown = match &opts.since {
        None => report.clone(),
        Some(old) => {
            let text = std::fs::read_to_string(old)
                .map_err(|_| CliError::FileNotFound(old.to_string()))?;
            baseline = Some((old.clone(), text.clone().into_bytes()));
            let previous: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
                CliError::InvalidArgs(format!("'{old}' is not a check report: {e}"))
            })?;
            ahsare_lang::diff_reports(&previous, &report).map_err(|why| {
                CliError::InvalidArgs(format!("cannot compare with '{old}': {why}"))
            })?
        }
    };
    if let Some(path) = &opts.save_report {
        let full = serde_json::to_string_pretty(&report)
            .map_err(|e| CliError::InvalidArgs(format!("cannot encode the check report: {e}")))?;
        let expected = baseline
            .as_ref()
            .filter(|(old, _)| same_file(old, path))
            .map(|(_, bytes)| bytes.as_slice());
        write_report_atomically(Path::new(path), &(full + "\n"), expected, None)
            .map_err(|e| CliError::InvalidArgs(format!("cannot write '{path}': {e}")))?;
    }
    let text = serde_json::to_string_pretty(&shown)
        .map_err(|e| CliError::InvalidArgs(format!("cannot encode the check report: {e}")))?;
    println!("{text}");
    if report["ok"] == serde_json::Value::Bool(true) {
        Ok(())
    } else {
        Err(CliError::Diagnostic(format!(
            "check failed for '{file_path}' (see the JSON diagnostics)"
        )))
    }
}

/// Whether two paths name the same existing file (a missing file is the same as nothing).
fn same_file(a: &str, b: &str) -> bool {
    crate::publish::same_file(Path::new(a), Path::new(b))
}

/// Where [`write_report_atomically`] stops in tests, as if the process were killed there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WriteStop {
    /// Part of the new report is in the temporary file.
    HalfWritten,
    /// The new report is complete in the temporary file, not yet moved into place.
    BeforeRename,
}

/// Writes a report so that `path` only ever holds the old or the new complete report: the
/// text goes to a temporary file in the same directory, is flushed to disk and read back as
/// JSON, then renamed over `path` (an atomic replace on the same file system). When
/// `expected` is given (the bytes of `path` as read for `--since`), the write is refused if
/// `path` changed meanwhile, so two agents sharing a baseline do not silently overwrite
/// each other's report.
pub(crate) fn write_report_atomically(
    path: &Path,
    text: &str,
    expected: Option<&[u8]>,
    stop: Option<WriteStop>,
) -> std::io::Result<()> {
    use std::io::Write;
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "report.json".into());
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        if stop == Some(WriteStop::HalfWritten) {
            f.write_all(&text.as_bytes()[..text.len() / 2])?;
            return Err(std::io::Error::other("stopped half-way (test)"));
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        let back = std::fs::read(&tmp)?;
        if serde_json::from_slice::<serde_json::Value>(&back).is_err() {
            return Err(std::io::Error::other(
                "the written report does not read back as JSON",
            ));
        }
        if stop == Some(WriteStop::BeforeRename) {
            return Err(std::io::Error::other("stopped before the rename (test)"));
        }
        if let Some(expected) = expected {
            let now = std::fs::read(path).unwrap_or_default();
            if now != expected {
                return Err(std::io::Error::other(
                    "it changed after it was read for --since (another run wrote it); check again",
                ));
            }
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() && stop.is_none() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Options of `ahsare run`.
#[derive(Clone, Copy, Debug)]
pub struct RunOptions {
    /// Print the entry function's non-Unit result as a final `Return value: ...` line.
    /// `--no-return-value` turns it off, so stdout is exactly the program's own output.
    pub show_return: bool,
    /// `--require-jit`: fail instead of falling back to the interpreter.
    pub require_jit: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            show_return: true,
            require_jit: false,
        }
    }
}

/// `AHSARE_PLAIN_ERRORS=1`: an uncaught error prints its message and line only, without the
/// values, the calls and the repair line (docs/DESIGN_V11.md).
pub(crate) fn plain_errors() -> bool {
    std::env::var_os("AHSARE_PLAIN_ERRORS").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Executes a general-purpose Ahsare program using the interpreter.
pub fn cmd_run(file_path: &str, opts: RunOptions) -> Result<()> {
    let bundle = load_program(file_path)?;
    let run = ahsare_lang::run_source(&bundle.source);
    report_run(&bundle, &run, opts)
}

/// Prints what an interpreter run produced: its lines, then the error report or the
/// `Return value:` line.
pub(crate) fn report_run(
    bundle: &SourceBundle,
    run: &ahsare_lang::ProgramRun,
    opts: RunOptions,
) -> Result<()> {
    if let Some(e) = &run.error {
        crate::hand_over::consider(&e.told(), run.error_line, run.began, &bundle.source);
    }
    // Lines printed before a runtime error are shown before the error, as a native binary does.
    for (i, log) in run.stdout.iter().enumerate() {
        if run.unfinished_line && i + 1 == run.stdout.len() {
            // The program's last write did not end its line.
            print!("{log}");
        } else {
            println!("{log}");
        }
    }
    // `--caught`: the runtime errors a `try` block took, which the program's output hides.
    for c in &run.caught.0 {
        let text = bundle.format_repair(&c.error, c.line, c.fault.as_ref());
        let text = text.strip_prefix("error: ").unwrap_or(&text);
        eprintln!("caught by `try`: {text}");
    }
    if run.caught.1 > 0 {
        eprintln!("… and {} more errors caught by `try`", run.caught.1);
    }
    if let Some(e) = &run.error {
        let mut text = if plain_errors() {
            bundle.format_diagnostic_at(e, run.error_line)
        } else {
            bundle.format_repair(e, run.error_line, run.fault.as_ref())
        };
        // What the error means for the files the run had changed.
        if let Some(note) = crate::way_back::finish(true) {
            text.push('\n');
            text.push_str(&note);
        }
        return Err(CliError::Diagnostic(text));
    }
    let note = crate::way_back::finish(run.exit_status.unwrap_or(0) != 0);
    // A plain program that ends itself with a status said what it wanted to say; that it can
    // be gone on with it does not know.
    if let Some(note) = note {
        if note.starts_with("atomic") {
            eprintln!("{note}");
        } else if let Some(line) = note.lines().find(|l| l.contains("= resume:")) {
            eprintln!("{}", line.trim());
        }
    }
    // `sys.exit(n)`: what was printed is out; the process ends with the status asked for.
    if let Some(status) = run.exit_status {
        if status != 0 {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            std::process::exit(status);
        }
        return Ok(());
    }
    if opts.show_return && run.return_value != Value::Unit {
        println!(
            "Return value: {}",
            format_observable_value(&run.return_value)
        );
    }
    Ok(())
}

/// `ahsare run --jit`: compiles the program with the Cranelift JIT and runs it in-process.
///
/// A program outside the JIT subset (see [`ahsare_lang::jit_run`]) falls back to the
/// interpreter after one explanatory line on stderr. Output, errors and the `Return value`
/// trailer are the interpreter's.
///
/// Every run prints one machine-readable line to stderr first, so automation that reads only
/// stdout or the exit status can still tell a JIT run from a fallback:
/// `ahsare: backend requested=jit actual=jit|interpreter compile_us=N reason="..."`.
/// With `--require-jit` a fallback is an error (exit status 1) and the program does not run.
pub fn cmd_run_jit(file_path: &str, opts: RunOptions) -> Result<()> {
    #[cfg(feature = "jit")]
    {
        use ahsare_lang::{jit_run, JitOutcome};
        use std::io::Write;

        let bundle = crate::run_auto::load_for_run(file_path)?;
        match jit_run(bundle.source.as_str(), file_path) {
            Err(e) => Err(CliError::Diagnostic(
                bundle.format_diagnostic_at(&e, ahsare_lang::last_error_line()),
            )),
            Ok(JitOutcome::Unsupported(reason)) => {
                eprintln!("{}", backend_line("interpreter", None, Some(&reason)));
                if opts.require_jit {
                    return Err(CliError::Diagnostic(format!(
                        "error: --require-jit: the JIT cannot compile this program: {reason}"
                    )));
                }
                eprintln!("ahsare: --jit: {reason}; running on the interpreter");
                cmd_run(file_path, opts)
            }
            Ok(JitOutcome::Executed(run)) => {
                eprintln!(
                    "{}",
                    backend_line("jit", Some(run.compile_time.as_micros()), None)
                );
                if std::env::var_os("AHSARE_JIT_TIMING").is_some_and(|v| v != "0") {
                    eprintln!(
                        "ahsare: jit: compiled in {:?}, ran in {:?}",
                        run.compile_time, run.run_time
                    );
                }
                let mut stdout = std::io::stdout().lock();
                stdout.write_all(run.output.as_bytes())?;
                stdout.flush()?;
                if let Some(e) = run.error {
                    return Err(CliError::Diagnostic(
                        bundle.format_diagnostic_at(&e, run.error_line),
                    ));
                }
                if let Some(value) = run.return_value.filter(|_| opts.show_return) {
                    println!("Return value: {value}");
                }
                Ok(())
            }
        }
    }
    #[cfg(not(feature = "jit"))]
    {
        let reason = "this build has no JIT (built without the `jit` feature)";
        eprintln!("{}", backend_line("interpreter", None, Some(reason)));
        if opts.require_jit {
            return Err(CliError::Diagnostic(format!(
                "error: --require-jit: {reason}"
            )));
        }
        eprintln!("ahsare: --jit: {reason}; running on the interpreter");
        cmd_run(file_path, opts)
    }
}

/// The machine-readable backend line of `ahsare run --jit` (see [`cmd_run_jit`]).
fn backend_line(actual: &str, compile_us: Option<u128>, reason: Option<&str>) -> String {
    let mut line = format!("ahsare: backend requested=jit actual={actual}");
    if let Some(us) = compile_us {
        line.push_str(&format!(" compile_us={us}"));
    }
    if let Some(r) = reason {
        line.push_str(&format!(" reason={:?}", r));
    }
    line
}

/// Compiles a general-purpose Ahsare source file to a standalone native binary (`-O3 -g`).
pub fn cmd_build(file_path: &str, out_path: &str) -> Result<()> {
    let bundle = crate::run_auto::load_for_run(file_path)?;
    let source = bundle.source.as_str();
    let report = compile_general_native(source, file_path, Path::new(out_path))
        .map_err(|e| CliError::Diagnostic(bundle.format_diagnostic(&e)))?;

    println!(
        "Built native binary '{}' ({} bytes C99 -> {} bytes binary)",
        report.output_path.display(),
        report.c_bytes,
        report.binary_bytes
    );
    Ok(())
}

/// Executes an Ahsare program with function-call tracing and microsecond profiling.
pub fn cmd_trace(file_path: &str) -> Result<()> {
    let bundle = load_program(file_path)?;
    let source = bundle.source.as_str();
    let report =
        trace_source(source).map_err(|e| CliError::Diagnostic(bundle.format_diagnostic(&e)))?;

    for log in &report.logs {
        println!("{log}");
    }

    println!(
        "Trace ({} call(s), {} µs total):",
        report.events.len(),
        report.total_us
    );
    for ev in &report.events {
        let indent = "  ".repeat(ev.depth);
        let args = ev.args.join(", ");
        println!(
            "{indent}├─ {}({args}) -> {} [{} µs]",
            ev.fn_name, ev.result, ev.elapsed_us
        );
    }

    if report.return_value != Value::Unit {
        println!(
            "Return value: {}",
            format_observable_value(&report.return_value)
        );
    }
    Ok(())
}

/// Formats an Ahsare source file to stdout or overwrites it in place when `write` is `true`.
pub fn cmd_fmt(file_path: &str, write: bool) -> Result<()> {
    let source = read_source_file(file_path)?;
    let formatted = format_source(&source);

    if write {
        std::fs::write(file_path, &formatted)?;
        println!("Formatted '{file_path}'");
    } else {
        print!("{formatted}");
    }
    Ok(())
}

/// Launches the interactive general-purpose Ahsare REPL.
pub fn cmd_repl() -> Result<()> {
    crate::repl::run_repl()?;
    Ok(())
}

/// Runs the full CPU T-MAC SIMD vs Dense/Sparse/LowRank/Bare-Metal C99 benchmark suite.
pub fn cmd_bench(config: &crate::bench::BenchConfig) -> Result<()> {
    let report = crate::bench::run_benchmark(config)?;
    print!("{}", report.format_table());
    Ok(())
}

/// Parses an AI-DSL kernel, proves its symbolic shapes, lowers it to the tensor IR, and
/// reports which code generators can execute it.
///
/// The command fails when the kernel does not parse, its shapes do not verify, or it cannot be
/// lowered to the IR. A backend that does not implement one of the kernel's weight formats is
/// reported as unsupported with the reason; it never silently substitutes another format.
pub fn cmd_kernel_check(file_path: &str) -> Result<()> {
    let source = read_source_file(file_path)?;
    let kernel = ahsare_ai_dsl::parse_ai_kernel(&source)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let proof =
        ahsare_ai_dsl::verify_shapes(&kernel).map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let ir =
        ahsare_ai_dsl::lower_to_ir(&kernel).map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let tokens = ahsare_ai_dsl::estimate_kernel_tokens(&ir, &source);

    let c99 = ahsare_ai_dsl::emit_bare_metal_c(&kernel).map_err(|e| e.to_string());
    let wgsl = ahsare_gpu::emit_wgsl_shader(&kernel).map_err(|e| e.to_string());
    let cuda = ahsare_gpu::emit_cuda_kernel(&kernel).map_err(|e| e.to_string());

    let hash_hex = kernel
        .kernel_hash
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();

    println!("AI-DSL Kernel Check Passed for '{file_path}'");
    println!("  Kernel Name: {}", kernel.name);
    println!("  Kernel Hash (BLAKE3): 0x{hash_hex}");
    println!("  Verified Steps ({}):", proof.steps.len());
    for step in &proof.steps {
        println!("    - {step}");
    }
    println!(
        "  Lowered IR: {} op(s), {} projection(s), dims batch={} dim={} hidden={}",
        ir.ops.len(),
        ir.projection_count,
        ir.batch_symbol,
        ir.dim_symbol,
        ir.hidden_symbol
    );
    println!("  Scope: shapes are proven; numerical correctness is only established by running a backend against the reference evaluator.");
    println!("  Backend Support:");
    println!("    - Reference evaluator (f32/f64): ok");
    for (label, result) in [
        ("Bare-metal C99", &c99),
        ("WebGPU WGSL", &wgsl),
        ("NVIDIA CUDA", &cuda),
    ] {
        match result {
            Ok(code) => println!("    - {label}: ok ({} bytes generated)", code.len()),
            Err(reason) => println!("    - {label}: unsupported ({reason})"),
        }
    }
    println!("  {}", tokens.describe());
    if let Ok(c_preview) = &c99 {
        println!("  Generated Bare-Metal C Preview (first 10 lines):");
        for line in c_preview.lines().take(10) {
            println!("    {line}");
        }
    }

    Ok(())
}

/// Emits standalone WebGPU WGSL or NVIDIA CUDA `.cu` code for a verified AI-DSL kernel.
pub fn cmd_gpu_emit(file_path: &str, target: &str, out_path: Option<&str>) -> Result<()> {
    let source = read_source_file(file_path)?;
    let kernel = ahsare_ai_dsl::parse_ai_kernel(&source)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    ahsare_ai_dsl::verify_shapes(&kernel).map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    let code = match target.to_ascii_lowercase().as_str() {
        "wgsl" | "webgpu" => ahsare_gpu::emit_wgsl_shader(&kernel)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?,
        "cuda" | "cu" => ahsare_gpu::emit_cuda_kernel(&kernel)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?,
        other => {
            return Err(CliError::InvalidArgs(format!(
                "unsupported gpu-emit target '{other}' (expected 'wgsl' or 'cuda')"
            )));
        }
    };

    if let Some(out) = out_path {
        if let Some(parent) = Path::new(out).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(out, &code)?;
        println!(
            "Emitted {target} GPU kernel ({} bytes) -> {out}",
            code.len()
        );
    } else {
        print!("{code}");
    }
    Ok(())
}

/// Runs a real WebGPU (`wgpu`) 1.58-bit FFN compute benchmark on the local GPU adapter for
/// the given workload shape.
///
/// Three outcomes are distinguished: numerics within tolerance (success), numerics outside
/// tolerance (error, non-zero exit), and no adapter (printed as `SKIPPED`; success unless
/// `require_gpu` is set, in which case it is an error).
pub fn cmd_gpu_bench(batch: usize, dim: usize, hidden: usize, require_gpu: bool) -> Result<()> {
    if batch == 0 || dim == 0 || hidden == 0 {
        return Err(CliError::InvalidArgs(
            "gpu-bench: --batch, --dim and --hidden must all be >= 1".into(),
        ));
    }
    const MAX_WEIGHT_ELEMENTS: usize = 1 << 26;
    if batch > 4096
        || dim
            .checked_mul(hidden)
            .is_none_or(|n| n > MAX_WEIGHT_ELEMENTS)
    {
        return Err(CliError::InvalidArgs(format!(
            "gpu-bench: --batch is limited to 4096 and dim * hidden to {MAX_WEIGHT_ELEMENTS} weight elements"
        )));
    }
    crate::bench::plan_ffn_memory(
        batch,
        dim,
        hidden,
        crate::bench::FfnPlanKind::Gpu,
        crate::bench::MAX_WORKING_BYTES,
    )
    .map_err(|e| CliError::InvalidArgs(format!("gpu-bench: {e}")))?;
    let w1_dense = ahsare_matrix::DenseMatF32::deterministic_init(dim, hidden, 42);
    let w2_dense = ahsare_matrix::DenseMatF32::deterministic_init(hidden, dim, 43);
    let x_mat = ahsare_matrix::DenseMatF32::deterministic_init(batch, dim, 7);
    let w1 = ahsare_matrix::BitMat158::from_f32_absmean(&w1_dense.data, dim, hidden)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let w2 = ahsare_matrix::BitMat158::from_f32_absmean(&w2_dense.data, hidden, dim)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    match ahsare_gpu::run_wgsl_gpu_benchmark_with_policy(&w1, &w2, &x_mat.data, batch, require_gpu) {
        Ok(rep) => {
            println!("========================================================================================");
            println!(
                "                    AHSARE {} WEBGPU (WGSL) GPU BENCHMARK",
                env!("CARGO_PKG_VERSION")
            );
            println!("========================================================================================");
            println!("  GPU Adapter:    {}", rep.adapter_name);
            println!("  Adapter type:   {}", rep.adapter_type);
            println!("  GPU Backend:    {}", rep.backend);
            println!(
                "  Shape:          batch={}, dim={}, hidden={} (output_len={})",
                rep.batch, rep.dim, rep.hidden, rep.output_len
            );
            println!(
                "  Shader:         {} bytes WGSL, {} compute pass(es) per dispatch (the emitted shader itself is what runs)",
                rep.wgsl_bytes, rep.compute_passes
            );
            println!(
                "  Host dispatch ({} warmup, {} timed): min={} µs | p50={} µs | p90={} µs | p95={} µs | p99={} µs | max={} µs",
                rep.warmup_iters,
                rep.timed_iters,
                rep.min_us,
                rep.p50_us,
                rep.p90_us,
                rep.p95_us,
                rep.p99_us,
                rep.max_us
            );
            println!(
                "  Host dispatch:  mean={:.2} µs | std_dev={:.2} µs (encode + submit + wait for completion)",
                rep.mean_us, rep.std_dev_us
            );
            match (rep.gpu_time_min_us, rep.gpu_time_p50_us, rep.gpu_time_p99_us) {
                (Some(min), Some(p50), Some(p99)) => println!(
                    "  On-device time: min={min:.2} µs | p50={p50:.2} µs | p99={p99:.2} µs (GPU timestamp queries)"
                ),
                _ => println!("  On-device time: n/a (adapter has no timestamp queries)"),
            }
            println!(
                "  One-off costs:  buffer upload={} µs | shader+pipeline compile={} µs | readback={} µs (excluded above)",
                rep.upload_us, rep.shader_compile_us, rep.readback_us
            );
            println!(
                "  Error vs CPU:   MAE={:.6} | RMSE={:.6} | MaxAbsErr={:.6} | RelL2={:.6} | CosSim={:.6}",
                rep.mae, rep.rmse, rep.max_abs_err, rep.rel_l2_err, rep.cosine_sim_vs_cpu
            );
            println!(
                "  Stability:      NaN={} | Inf={} | Checksum={:.6}",
                rep.nan_count, rep.inf_count, rep.checksum
            );
            println!("========================================================================================");
            finish_gpu_verification(
                classify_gpu_numerics(rep.rel_l2_err, rep.nan_count, rep.inf_count),
                require_gpu,
            )
        }
        Err(ahsare_gpu::GpuError::NoAdapter) => {
            finish_gpu_verification(GpuVerification::Skipped, require_gpu)
        }
        Err(e) => Err(CliError::InvalidArgs(format!("GPU benchmark error: {e}"))),
    }
}

/// Maximum relative L2 error between GPU and CPU outputs accepted by `gpu-bench`.
const GPU_REL_L2_TOLERANCE: f64 = 1e-3;

/// Outcome of the GPU-vs-CPU numeric verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GpuVerification {
    /// Outputs agree within tolerance and are finite.
    Passed,
    /// Outputs disagree or contain NaN/Inf; the string says why.
    OutOfTolerance(String),
    /// No GPU adapter was available, so nothing was verified.
    Skipped,
}

/// Prints the verification verdict and maps it to the command result: pass succeeds,
/// out-of-tolerance fails, and a skip succeeds unless `require_gpu` is set.
pub(crate) fn finish_gpu_verification(verdict: GpuVerification, require_gpu: bool) -> Result<()> {
    match verdict {
        GpuVerification::Passed => {
            println!("  GPU numeric verification: PASSED");
            Ok(())
        }
        GpuVerification::OutOfTolerance(why) => {
            println!("  GPU numeric verification: FAILED ({why})");
            Err(CliError::InvalidArgs(format!(
                "gpu-bench: GPU output is outside tolerance ({why})"
            )))
        }
        GpuVerification::Skipped => {
            println!(
                "GPU numeric verification: SKIPPED (no GPU hardware adapter available in this environment)"
            );
            if require_gpu {
                Err(CliError::InvalidArgs(
                    "gpu-bench: no GPU adapter available and --require-gpu (or AHSARE_REQUIRE_GPU=1) was set"
                        .into(),
                ))
            } else {
                Ok(())
            }
        }
    }
}

/// Classifies a completed GPU run from its error against the CPU reference and its NaN/Inf counts.
pub(crate) fn classify_gpu_numerics(rel_l2_err: f64, nan: usize, inf: usize) -> GpuVerification {
    if nan > 0 || inf > 0 {
        return GpuVerification::OutOfTolerance(format!("NaN={nan}, Inf={inf}"));
    }
    if !rel_l2_err.is_finite() || rel_l2_err > GPU_REL_L2_TOLERANCE {
        return GpuVerification::OutOfTolerance(format!(
            "RelL2={rel_l2_err:.6} exceeds {GPU_REL_L2_TOLERANCE}"
        ));
    }
    GpuVerification::Passed
}

/// Best-effort CPU model string (`model name` from `/proc/cpuinfo` on Linux).
fn cpu_model_name() -> Option<String> {
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    cpuinfo.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        let key = key.trim();
        (key == "model name" || key == "Hardware" || key == "Model")
            .then(|| value.trim().to_string())
            .filter(|v| !v.is_empty())
    })
}

/// One-line host description used by benchmark headers: OS, architecture, CPU model when the
/// platform exposes it, and the number of logical cores.
pub(crate) fn host_description() -> String {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let cpu = cpu_model_name().unwrap_or_else(|| "unknown CPU model".to_string());
    format!(
        "{} / {} | {cpu} | {cores} logical core(s)",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// Detects host CPU SIMD backend capabilities at runtime without compile-time assumptions.
fn detect_cpu_simd_backend() -> (&'static str, &'static str, bool) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        let has_avx512bw = std::arch::is_x86_feature_detected!("avx512bw");
        let has_avx2 = std::arch::is_x86_feature_detected!("avx2");
        let has_fma = std::arch::is_x86_feature_detected!("fma");
        if has_avx512bw {
            ("AVX-512", "AVX-512 T-MAC CPU", true)
        } else if has_avx2 && has_fma {
            ("AVX2 + FMA (T-MAC SIMD active)", "AVX2 T-MAC CPU", true)
        } else if has_avx2 {
            ("AVX2 (T-MAC SIMD active)", "AVX2 T-MAC CPU", true)
        } else {
            ("Scalar x86 fallback", "Scalar CPU", false)
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        if std::arch::is_aarch64_feature_detected!("neon") {
            ("ARM64 NEON (T-MAC SIMD active)", "ARM64 NEON T-MAC", true)
        } else {
            ("Scalar portable", "Scalar CPU", false)
        }
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")))]
    {
        ("Scalar portable", "Scalar CPU", false)
    }
}

/// Probes `clang --version` (or `cc --version`) on `PATH`, returning the first non-empty line.
fn probe_c99_toolchain() -> String {
    for tool in ["clang", "cc"] {
        if let Ok(out) = std::process::Command::new(tool).arg("--version").output() {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                if let Some(first_line) = stdout
                    .lines()
                    .chain(stderr.lines())
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                {
                    return first_line.to_string();
                }
                return tool.to_string();
            }
        }
    }
    "Not found on PATH".to_string()
}

/// Probes and prints host hardware capabilities (CPU SIMD, `wgpu` GPU adapter, C99 compiler,
/// and recommended Ahsare execution profile).
pub fn cmd_sysinfo() -> Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let (cpu_simd, cpu_short, has_simd) = detect_cpu_simd_backend();
    let gpu_info = ahsare_gpu::probe_gpu_adapter_info();
    let gpu_display = match &gpu_info {
        Some((name, backend)) => format!("{name} ({backend})"),
        None => "None (CPU-only / headless)".to_string(),
    };
    let c99 = probe_c99_toolchain();
    let tile = if has_simd || gpu_info.is_some() {
        64
    } else {
        32
    };
    let recommended = match &gpu_info {
        Some((_, backend)) => format!("{cpu_short} + {backend} WGSL GPU, @tile({tile})"),
        None => format!("{cpu_short}, @tile({tile})"),
    };

    println!(
        "========================================================================================"
    );
    println!("                      AHSARE {version} HOST HARDWARE CAPABILITIES");
    println!(
        "========================================================================================"
    );
    println!("  Ahsare Version:       {version}");
    println!("  OS / Architecture:    {os} / {arch}");
    println!(
        "  CPU Model:            {}",
        cpu_model_name().unwrap_or_else(|| "unknown".to_string())
    );
    println!("  Logical CPU Cores:    {cores}");
    println!("  CPU SIMD Backend:     {cpu_simd}");
    println!("  GPU Adapter (wgpu):   {gpu_display}");
    println!("  Native C99 Toolchain: {c99}");
    println!("  Recommended Profile:  {recommended}");
    println!(
        "========================================================================================"
    );
    Ok(())
}

/// Peak resident set size of this process in bytes (Linux `VmHWM`), if the OS reports it.
fn proc_status_bytes(key: &str) -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.split(':').next() == Some(key))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

fn peak_rss_bytes() -> Option<u64> {
    proc_status_bytes("VmHWM")
}

/// Options for [`cmd_infer_opts`].
#[derive(Debug, Clone, PartialEq)]
pub struct InferOptions {
    /// Tokens to generate (>= 1).
    pub tokens: usize,
    /// Group size for the `--demo` quantization.
    pub group_size: Option<usize>,
    /// Accept a model without an embedded `ahsare.*` config, guessing the head count.
    pub allow_inferred_config: bool,
    /// KV cache precision.
    pub kv: KvPrecision,
    /// Memory-map the model file (default) instead of reading it into memory.
    pub mmap: bool,
    /// `--demo` only: store the embedding table and LM head as int8 in the evaluated `.ahsq`.
    pub int8_embeddings: bool,
    /// Hugging Face `tokenizer.json` used to encode `prompt` and decode the output.
    pub tokenizer: Option<String>,
    /// Text prompt (needs `tokenizer`); without it the fixed demo token IDs are used.
    pub prompt: Option<String>,
}

impl Default for InferOptions {
    fn default() -> Self {
        Self {
            tokens: 12,
            group_size: None,
            allow_inferred_config: false,
            kv: KvPrecision::F32,
            mmap: true,
            int8_embeddings: false,
            tokenizer: None,
            prompt: None,
        }
    }
}

/// Human-readable byte count (B, KiB, MiB, GiB).
fn mib(bytes: u64) -> String {
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KiB", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} MiB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GiB", b / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Runs end-to-end Transformer inference on `--demo` (with FP32 vs `.ahsq` parity evaluation)
/// or on a pre-quantized `<model.ahsq>` checkpoint. `allow_inferred_config` accepts archives
/// without an embedded model config (attention heads are then guessed from the hidden width,
/// which can be wrong); `kv` selects the Key/Value cache precision.
pub fn cmd_infer_opts(path_or_demo: &str, opts: &InferOptions) -> Result<()> {
    let InferOptions {
        tokens,
        group_size,
        allow_inferred_config,
        kv,
        mmap,
        int8_embeddings,
        tokenizer,
        prompt,
    } = opts.clone();
    if tokens == 0 {
        return Err(CliError::InvalidArgs("tokens must be >= 1".into()));
    }
    if tokenizer.is_some() != prompt.is_some() {
        return Err(CliError::InvalidArgs(
            "--tokenizer and --prompt must be given together".into(),
        ));
    }
    if tokenizer.is_some() && (path_or_demo == "--demo" || path_or_demo == "demo") {
        return Err(CliError::InvalidArgs(
            "--tokenizer/--prompt need a <model.ahsq> (the demo model has no vocabulary)".into(),
        ));
    }
    if group_size == Some(0) {
        return Err(CliError::InvalidArgs("group_size must be >= 1".into()));
    }

    let demo_prompt = [1usize, 2, 3, 4];

    if path_or_demo == "--demo" || path_or_demo == "demo" {
        let cfg = TransformerConfig::demo_micro();
        let st_bytes = write_demo_transformer_safetensors(&cfg);
        let eval_tokens: [usize; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let mut opts = QuantizeOptions {
            group_size,
            ..QuantizeOptions::llm_default()
        };
        if int8_embeddings {
            opts = opts.with_int8_embeddings();
        }
        let rep = evaluate_fp32_vs_ahsq(&st_bytes, &cfg, &demo_prompt, &eval_tokens, tokens, opts)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

        let group_display = group_size
            .map(|g| g.to_string())
            .unwrap_or_else(|| "per-tensor".to_string());

        println!("========================================================================================");
        println!(
            "             AHSARE {} TRANSFORMER INFERENCE DEMO (FP32 vs 1.58-BIT .ahsq)",
            env!("CARGO_PKG_VERSION")
        );
        println!("========================================================================================");
        println!(
            "  Config:        num_layers={} | dim={} | hidden_dim={} | num_heads={} | vocab_size={} | group_size={group_display}",
            cfg.num_layers, cfg.dim, cfg.hidden_dim, cfg.num_heads, cfg.vocab_size
        );
        println!(
            "  Footprint:     fp32_model_bytes={} B | ahsq_model_bytes={} B | compression_ratio={:.2}x | quantized_layers={} | preserved_tensors={}",
            rep.fp32_model_bytes,
            rep.ahsq_model_bytes,
            rep.compression_ratio,
            rep.quantized_layers,
            rep.preserved_tensors
        );
        println!(
            "  Accuracy/LM:   fp32_perplexity={:.4} | ahsq_perplexity={:.4} | kl_divergence={:.6}",
            rep.fp32_perplexity, rep.ahsq_perplexity, rep.kl_divergence
        );
        println!(
            "  Logit Parity:  top1_agreement={:.2}% | top5_agreement={:.2}% | MAE={:.6} | RMSE={:.6} | CosSim={:.6}",
            rep.top1_agreement_pct,
            rep.top5_agreement_pct,
            rep.logit_mae,
            rep.logit_rmse,
            rep.logit_cosine_sim
        );
        println!(
            "  FP32 Timing:   ttft={} µs | decode={:.2} tok/s | generated={:?}",
            rep.fp32_ttft_us, rep.fp32_tokens_per_sec, rep.fp32_generated
        );
        println!(
            "  AHSQ Timing:   ttft={} µs | decode={:.2} tok/s | generated={:?}",
            rep.ahsq_ttft_us, rep.ahsq_tokens_per_sec, rep.ahsq_generated
        );
        println!("========================================================================================");
        return Ok(());
    }

    let path = Path::new(path_or_demo);
    if !path.exists() {
        return Err(CliError::FileNotFound(path_or_demo.to_string()));
    }
    let file_bytes = std::fs::metadata(path)?.len();
    // Tensors are views into the file image: the loaded model adds no copy of the weights.
    // Mapped, the image is shared page cache paged in from the file rather than private memory.
    let model = if mmap {
        AhsqModel::load_mmap(path)
    } else {
        AhsqModel::load_owned(std::fs::read(path)?)
    }
    .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let cfg = if allow_inferred_config {
        TransformerConfig::infer_from_ahsq_with(&model, true)
    } else {
        TransformerConfig::infer_from_ahsq(&model)
    }
    .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    // Weights move into the runner; quantized and 16/32-bit tensors stay views into the file.
    let runner = TransformerRunner::from_ahsq_owned(model, cfg.clone())
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let tok = match &tokenizer {
        Some(tp) => Some(
            Tokenizer::from_file(Path::new(tp))
                .map_err(|e| CliError::InvalidArgs(e.to_string()))?,
        ),
        None => None,
    };
    let (prompt_ids, prompt_text) = match (&tok, &prompt) {
        (Some(t), Some(text)) => {
            let ids: Vec<usize> = t.encode(text).into_iter().map(|i| i as usize).collect();
            if let Some(&bad) = ids.iter().find(|&&i| i >= cfg.vocab_size) {
                return Err(CliError::InvalidArgs(format!(
                    "the tokenizer produced id {bad} but the model's vocabulary has {} entries: \
                     this tokenizer.json does not belong to this model",
                    cfg.vocab_size
                )));
            }
            if ids.is_empty() {
                return Err(CliError::InvalidArgs(
                    "the prompt encodes to no tokens (empty text and no BOS token)".into(),
                ));
            }
            (ids, Some(text.clone()))
        }
        _ => (demo_prompt.to_vec(), None),
    };
    let gen = runner
        .generate_greedy_with(&prompt_ids, tokens, kv)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    println!(
        "========================================================================================"
    );
    println!(
        "                AHSARE {} TRANSFORMER INFERENCE (.ahsq)",
        env!("CARGO_PKG_VERSION")
    );
    println!(
        "========================================================================================"
    );
    println!("  Model Path:    {path_or_demo}");
    println!(
        "  Config:        num_layers={} | dim={} | hidden_dim={} | num_heads={} | num_kv_heads={} | vocab_size={}",
        cfg.num_layers, cfg.dim, cfg.hidden_dim, cfg.num_heads, cfg.num_kv_heads, cfg.vocab_size
    );
    if let Some(text) = &prompt_text {
        println!("  Prompt:        {text:?}");
    }
    println!(
        "  Prompt IDs:    {:?} (len={}) | Requested Tokens: {tokens}",
        prompt_ids, gen.prompt_len
    );
    println!(
        "  Performance:   TTFT={} µs | Decode={:.2} tok/s (elapsed={} µs)",
        gen.ttft_us, gen.tokens_per_sec, gen.decode_elapsed_us
    );
    println!("  Generated IDs: {:?}", gen.generated_tokens);
    if let Some(t) = &tok {
        let (continuation, full) = decode_continuation(t, &prompt_ids, &gen.generated_tokens);
        println!("  Generated Text: {continuation:?}");
        println!("  Full Text:      {full:?}");
    }
    let f32_kv = KvCache::bytes_per_position(&cfg, KvPrecision::F32) * cfg.max_seq_len;
    println!(
        "  Memory:        file={} ({}) | weights={} (read in place from the file image) | KV cache ({})={} for {} positions (f32 at max_seq_len={}: {})",
        mib(file_bytes),
        if mmap { "memory-mapped" } else { "read into memory" },
        mib(runner.weight_bytes() as u64),
        gen.kv_precision.name(),
        mib(gen.kv_cache_bytes as u64),
        gen.prompt_len + gen.generated_tokens.len().saturating_sub(1),
        cfg.max_seq_len,
        mib(f32_kv as u64)
    );
    match peak_rss_bytes() {
        Some(peak) => println!(
            "  Peak RSS:      {} (whole process, measured by the OS)",
            mib(peak)
        ),
        None => println!("  Peak RSS:      not reported on this OS"),
    }
    if let (Some(anon), Some(file)) = (proc_status_bytes("RssAnon"), proc_status_bytes("RssFile")) {
        // Pages of a file on tmpfs are counted as shared memory, not as file pages.
        let mapped = file + proc_status_bytes("RssShmem").unwrap_or(0);
        println!(
            "  Resident now:  private={} | mapped file pages={} (shared by every process mapping the same file; for a file on disk the OS can drop and re-read them)",
            mib(anon),
            mib(mapped)
        );
    }
    println!(
        "========================================================================================"
    );
    Ok(())
}

/// Decodes the generated ids as a continuation of the prompt: `(continuation, full text)`.
///
/// The whole sequence is decoded and the decoded prompt is removed from its front, so a
/// leading space (SentencePiece `▁`) or a multi-byte character split across the prompt/output
/// boundary is rendered correctly; if the prompt text is not a prefix, the generated ids are
/// decoded on their own.
pub(crate) fn decode_continuation(
    tok: &Tokenizer,
    prompt_ids: &[usize],
    generated: &[usize],
) -> (String, String) {
    let to_u32 = |ids: &[usize]| -> Vec<u32> { ids.iter().map(|&i| i as u32).collect() };
    let prompt_u32 = to_u32(prompt_ids);
    let mut all = prompt_u32.clone();
    all.extend(to_u32(generated));
    let full = tok.decode(&all);
    let prompt_text = tok.decode(&prompt_u32);
    let continuation = match full.strip_prefix(prompt_text.as_str()) {
        Some(rest) => rest.to_string(),
        None => tok.decode(&to_u32(generated)),
    };
    (continuation, full)
}

/// `ahsare tokenize <tokenizer.json> "text"`: prints the token ids of `text` and the decoded
/// round trip. `add_special` controls the BOS/EOS tokens of the tokenizer's post-processor.
pub fn cmd_tokenize(tokenizer_path: &str, text: &str, add_special: bool) -> Result<()> {
    let path = Path::new(tokenizer_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(tokenizer_path.to_string()));
    }
    let tok = Tokenizer::from_file(path).map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let ids = tok.encode_with(text, add_special);
    let round_trip = tok.decode(&ids);
    println!("Text:       {text:?}");
    println!("IDs:        {ids:?} ({} tokens)", ids.len());
    let pieces: Vec<String> = ids
        .iter()
        .map(|&i| {
            tok.id_to_token(i)
                .unwrap_or("<out of vocabulary>")
                .to_string()
        })
        .collect();
    println!("Tokens:     {pieces:?}");
    println!(
        "Round trip: {round_trip:?} ({})",
        if round_trip == text {
            "identical"
        } else {
            "differs from the input: special tokens are dropped and some tokenizers normalize text"
        }
    );
    Ok(())
}

/// Loads a Hugging Face `.safetensors` file, sharded directory (`model.safetensors.index.json`),
/// or `--demo`, quantizes weights to 1.58-bit `BitMat158`, optionally writes a checksum-verified
/// `.ahsq` archive, and verifies reload.
#[cfg(test)]
pub fn cmd_quantize(
    path_or_demo: &str,
    out_path: Option<&str>,
    group_size: Option<usize>,
    preserve_sensitive: bool,
) -> Result<()> {
    cmd_quantize_opts(
        path_or_demo,
        out_path,
        group_size,
        preserve_sensitive,
        false,
        WeightBits::Ternary,
    )
}

/// [`cmd_quantize`] that can also store the embedding table and LM head as int8 with one
/// scale per token (`--int8-embeddings`).
pub fn cmd_quantize_opts(
    path_or_demo: &str,
    out_path: Option<&str>,
    group_size: Option<usize>,
    preserve_sensitive: bool,
    int8_embeddings: bool,
    bits: WeightBits,
) -> Result<()> {
    // A Hugging Face checkpoint directory (config.json present) goes through the Llama importer.
    // Its embeddings, LM head and norms always stay full precision: ternary embeddings would
    // make a real model unusable, and this is the only layout `infer` can run.
    let is_hf = path_or_demo != "--demo"
        && path_or_demo != "demo"
        && ahsare_safetensors::is_hf_checkpoint_dir(Path::new(path_or_demo));
    let preserve_sensitive = preserve_sensitive || is_hf;
    let mut opts = if preserve_sensitive {
        QuantizeOptions::llm_default()
    } else {
        QuantizeOptions::default()
    };
    opts.group_size = group_size;
    opts = opts.with_weight_bits(bits);
    if int8_embeddings {
        opts = opts.with_int8_embeddings();
    }

    // Refuse before any work if the output would overwrite the input (or any of its shards).
    if let Some(out) = out_path {
        if path_or_demo != "--demo" && path_or_demo != "demo" {
            let p = Path::new(path_or_demo);
            if p.exists() {
                crate::publish::reject_output_aliasing_input(
                    p,
                    Path::new(out),
                    is_sharded_input(p),
                )?;
            }
        }
    }

    let (ahsq_bytes, report) = if path_or_demo == "--demo" || path_or_demo == "demo" {
        let bytes = ahsare_safetensors::write_demo_safetensors(256, 512);
        quantize_safetensors_to_ahsq(&bytes, opts)
            .map_err(|e| CliError::InvalidArgs(e.to_string()))?
    } else {
        let p = Path::new(path_or_demo);
        if !p.exists() {
            return Err(CliError::FileNotFound(path_or_demo.to_string()));
        }
        if is_hf {
            let cfg = ahsare_safetensors::HfLlamaConfig::from_dir(p)
                .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
            println!(
                "Hugging Face checkpoint: {} ({} layers, dim {}, {} heads / {} KV heads, vocab {}, tied embeddings: {})",
                cfg.architecture,
                cfg.transformer.num_layers,
                cfg.transformer.dim,
                cfg.transformer.num_heads,
                cfg.transformer.num_kv_heads,
                cfg.transformer.vocab_size,
                cfg.tie_word_embeddings
            );
            ahsare_safetensors::quantize_hf_dir(p, opts)
                .map_err(|e| CliError::InvalidArgs(e.to_string()))?
        } else if is_sharded_input(p) {
            quantize_sharded_safetensors_dir(p, opts)
                .map_err(|e| CliError::InvalidArgs(e.to_string()))?
        } else {
            let bytes = std::fs::read(p)?;
            quantize_safetensors_to_ahsq(&bytes, opts)
                .map_err(|e| CliError::InvalidArgs(e.to_string()))?
        }
    };

    let verified_model =
        AhsqModel::load(&ahsq_bytes).map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    // Consistency check first: nothing is published unless the encoded model matches the report.
    // 4/8-bit layers are stored as an integer tensor plus a scale tensor among the preserved ones.
    let int_layers = verified_model
        .preserved_tensors()
        .iter()
        .filter(|t| ahsare_safetensors::intq::is_group_scale_name(&t.name))
        .count();
    if verified_model.quantized_layers().len() + int_layers != report.layers.len()
        || verified_model.preserved_tensors().len() != report.preserved_tensors
    {
        return Err(CliError::InvalidArgs(
            "AHSQ verification failed: the encoded model does not match the quantization report"
                .into(),
        ));
    }

    // Publish last: a unique exclusive temp file beside the output is written, fsynced and
    // verified, then renamed over the destination, so a failed or interrupted run leaves the
    // input and any previous output untouched.
    if let Some(out) = out_path {
        let out_file = Path::new(out);
        if let Some(parent) = out_file.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        publish_verified_ahsq(path_or_demo, out_file, &ahsq_bytes)?;
    }

    println!(
        "========================================================================================"
    );
    println!(
        "            AHSARE {} SAFETENSORS -> {}-BIT (.ahsq) QUANTIZATION",
        env!("CARGO_PKG_VERSION"),
        bits.name()
    );
    println!(
        "========================================================================================"
    );
    println!(
        "  Layers Quantized: {} | Preserved Tensors: {} | Group Size: {} | Preserve Sensitive: {}",
        report.layers.len(),
        report.preserved_tensors,
        match (group_size, bits.int_bits()) {
            (Some(g), _) => g.to_string(),
            (None, Some(_)) => ahsare_safetensors::intq::DEFAULT_INT_GROUP_SIZE.to_string(),
            (None, None) => "per-tensor".to_string(),
        },
        preserve_sensitive
    );
    for layer in &report.layers {
        println!(
            "  - {:<36} {:?} {:?}: source_bytes={} B -> stored={} B ({:.2}x vs FP32, cos_sim={:.6}, MAE={:.6}, RMSE={:.6}, MaxAbsErr={:.6})",
            layer.name,
            layer.source_dtype,
            layer.shape,
            layer.source_bytes,
            layer.t158_bytes,
            layer.ram_reduction_vs_fp32,
            layer.cosine_sim_tmac_vs_dense,
            layer.mae,
            layer.rmse,
            layer.max_abs_err
        );
    }
    println!(
        "----------------------------------------------------------------------------------------"
    );
    println!(
        "  source_bytes={} B | FP32 Equivalent={} B | total_t158_bytes={} B | estimated_peak_ram_bytes={} B",
        report.total_source_bytes,
        report.total_fp32_bytes,
        report.total_t158_bytes,
        report.estimated_peak_ram_bytes
    );
    // The estimate above is a model of the quantizer's buffers; this is what the operating
    // system actually recorded for the whole process (input file, output archive, verification).
    match ahsare_safetensors::peak_rss_bytes() {
        Some(peak) => {
            println!("  measured_process_peak_rss_bytes={peak} B (OS high-water mark for this run)")
        }
        None => println!("  measured_process_peak_rss_bytes=n/a (not reported on this platform)"),
    }
    println!(
        "  Overall RAM Reduction (vs FP32): {:.2}x | quantized_coverage_pct={:.2}% | preserved_tensors={}",
        report.overall_ram_reduction_vs_fp32,
        report.quantized_coverage_pct,
        report.preserved_tensors
    );
    println!(
        "  min_cosine_sim={} | MAE={} | RMSE={} | MaxAbsErr={}",
        format_opt_metric(report.min_cosine_sim),
        format_opt_metric(report.mae),
        format_opt_metric(report.rmse),
        format_opt_metric(report.max_abs_err)
    );
    if let Some(out) = out_path {
        println!(
            "  Written & Verified .ahsq: '{out}' ({} bytes, payload_fnv64=0x{:016x}, layers={}, preserved={})",
            ahsq_bytes.len(),
            verified_model.payload_fnv64(),
            verified_model.quantized_layers().len(),
            verified_model.preserved_tensors().len()
        );
    }
    println!(
        "========================================================================================"
    );
    Ok(())
}

/// Whether a quantize input names a sharded checkpoint (a directory or a `*index.json`).
fn is_sharded_input(p: &Path) -> bool {
    p.is_dir()
        || p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with("index.json"))
}

/// Publishes the encoded archive, re-checking right before the rename that the destination
/// still does not alias the input.
fn publish_verified_ahsq(input: &str, out: &Path, ahsq_bytes: &[u8]) -> Result<()> {
    crate::publish::publish_verified(out, ahsq_bytes, || {
        if input != "--demo" && input != "demo" {
            let p = Path::new(input);
            if p.exists() {
                crate::publish::reject_output_aliasing_input(p, out, is_sharded_input(p))?;
            }
        }
        Ok(())
    })
}

/// Loads a `.ahsq` quantized model archive, verifies its checksum, and prints its inspection summary.
pub fn cmd_inspect(file_path: &str) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let bytes = std::fs::read(path)?;
    let model = AhsqModel::load(&bytes).map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    print!("{}", model.inspect_summary());
    Ok(())
}

/// Starts the stdio MCP JSON-RPC 2.0 server for AI coding agents.
pub fn cmd_mcp() -> Result<()> {
    ahsare_mcp::set_build_commit(env!("AHSARE_GIT_COMMIT"));
    ahsare_mcp::run_stdio_server()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example_path(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name)
    }

    #[test]
    fn an_interrupted_report_write_leaves_the_old_report_whole() {
        let dir = std::env::temp_dir().join(format!("ahsare_atomic_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("r.json");
        let old = "{\"kind\": \"snapshot\", \"n\": 1}\n";
        let new = format!(
            "{{\"kind\": \"snapshot\", \"n\": 2, \"pad\": \"{}\"}}\n",
            "x".repeat(4000)
        );
        for stop in [WriteStop::HalfWritten, WriteStop::BeforeRename] {
            std::fs::write(&path, old).unwrap();
            assert!(write_report_atomically(&path, &new, None, Some(stop)).is_err());
            // Whatever was left in the temporary file, the report itself is the old one.
            assert_eq!(std::fs::read_to_string(&path).unwrap(), old, "{stop:?}");
        }
        write_report_atomically(&path, &new, None, None).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
        // A first write creates the file.
        let fresh = dir.join("fresh.json");
        write_report_atomically(&fresh, old, None, None).unwrap();
        assert_eq!(std::fs::read_to_string(&fresh).unwrap(), old);
        // Text that is not JSON never replaces a report.
        assert!(write_report_atomically(&path, "{half", None, None).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
        // A baseline another run replaced after it was read is not overwritten.
        let seen = new.clone().into_bytes();
        std::fs::write(&path, old).unwrap();
        let err = write_report_atomically(&path, &new, Some(&seen), None).unwrap_err();
        assert!(
            err.to_string().contains("changed after it was read"),
            "{err}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
        write_report_atomically(&path, &new, Some(old.as_bytes()), None).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp") && !n.contains(&std::process::id().to_string()))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_report_is_never_saved_over_the_program() {
        let dir = std::env::temp_dir().join(format!("ahsare_selfsave_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prog = dir.join("p.ahs");
        std::fs::write(&prog, "print(1)\n").unwrap();
        let p = prog.to_str().unwrap().to_string();
        let opts = CheckJsonOptions {
            save_report: Some(p.clone()),
            ..CheckJsonOptions::default()
        };
        let err = cmd_check_json(&p, &opts).unwrap_err();
        assert!(err.to_string().contains("is the program itself"), "{err}");
        assert_eq!(std::fs::read_to_string(&prog).unwrap(), "print(1)\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cmd_bench_and_kernel_check() {
        let quick = crate::bench::BenchConfig {
            batch: 2,
            dim: 32,
            hidden: 48,
            rank: 4,
            iters: 2,
        };
        assert!(cmd_bench(&quick).is_ok());
        assert!(matches!(
            cmd_bench(&crate::bench::BenchConfig { rank: 0, ..quick }),
            Err(CliError::InvalidArgs(_))
        ));

        // A kernel with a weight format the C99/GPU generators do not implement still passes
        // the shape check and is reported per backend instead of being compiled as ternary.
        let sparse_example = example_path("mlp_sparse.ahs");
        assert!(sparse_example.exists());
        assert!(cmd_kernel_check(sparse_example.to_str().unwrap()).is_ok());

        let ffn_example = example_path("ffn_t158.ahs");
        assert!(ffn_example.exists());
        assert!(cmd_kernel_check(ffn_example.to_str().unwrap()).is_ok());

        let tmp = std::env::temp_dir().join(format!("ahsare_kcheck_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let ahs_file = tmp.join("ffn.ahs");
        std::fs::write(&ahs_file, ahsare_ai_dsl::AHSARE_FFN_V2).unwrap();
        assert!(cmd_kernel_check(ahs_file.to_str().unwrap()).is_ok());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_gpu_emit_and_quantize_demo() {
        let ffn_example = example_path("ffn_t158.ahs");
        let tmp = std::env::temp_dir().join(format!("ahsare_gpu_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();

        let wgsl_out = tmp.join("ffn.wgsl");
        let cuda_out = tmp.join("ffn.cu");
        cmd_gpu_emit(
            ffn_example.to_str().unwrap(),
            "wgsl",
            Some(wgsl_out.to_str().unwrap()),
        )
        .unwrap();
        cmd_gpu_emit(
            ffn_example.to_str().unwrap(),
            "cuda",
            Some(cuda_out.to_str().unwrap()),
        )
        .unwrap();

        let wgsl = std::fs::read_to_string(&wgsl_out).unwrap();
        let cuda = std::fs::read_to_string(&cuda_out).unwrap();
        assert!(wgsl.contains("@compute"));
        assert!(cuda.contains("__global__"));

        let ahsq_out = tmp.join("demo.ahsq");
        cmd_quantize("--demo", Some(ahsq_out.to_str().unwrap()), None, false).unwrap();
        assert!(ahsq_out.exists());
        cmd_inspect(ahsq_out.to_str().unwrap()).unwrap();

        let loaded = AhsqModel::load(&std::fs::read(&ahsq_out).unwrap()).unwrap();
        assert_eq!(loaded.quantized_layers().len(), 3);
        assert_eq!(loaded.preserved_tensors().len(), 1);
        assert!(loaded.inspect_summary().contains("AHSQ Model Summary"));

        // Group-size quantization also writes and inspects cleanly.
        let ahsq_grouped = tmp.join("demo_g64.ahsq");
        cmd_quantize(
            "--demo",
            Some(ahsq_grouped.to_str().unwrap()),
            Some(64),
            false,
        )
        .unwrap();
        cmd_inspect(ahsq_grouped.to_str().unwrap()).unwrap();

        assert!(cmd_gpu_bench(4, 64, 128, false).is_ok());
        assert!(matches!(
            cmd_gpu_bench(0, 64, 128, false),
            Err(CliError::InvalidArgs(_))
        ));
        assert!(matches!(
            cmd_gpu_bench(1, usize::MAX, 2, false),
            Err(CliError::InvalidArgs(_))
        ));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_inspect_missing_or_corrupt_file_fails_cleanly() {
        let missing = std::env::temp_dir().join("ahsare_does_not_exist_12345.ahsq");
        assert!(matches!(
            cmd_inspect(missing.to_str().unwrap()),
            Err(CliError::FileNotFound(_))
        ));

        let tmp = std::env::temp_dir().join(format!("ahsare_inspect_bad_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let bad_ahsq = tmp.join("bad.ahsq");
        std::fs::write(&bad_ahsq, b"NOT_AHSQ").unwrap();
        assert!(matches!(
            cmd_inspect(bad_ahsq.to_str().unwrap()),
            Err(CliError::InvalidArgs(_))
        ));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_run_and_check_examples() {
        for name in ["word_freq.ahs", "finance_units.ahs", "fib_native.ahs"] {
            let path = example_path(name);
            if path.exists() {
                cmd_check(path.to_str().unwrap()).unwrap();
                cmd_run(path.to_str().unwrap(), RunOptions::default()).unwrap();
            }
        }
    }

    #[test]
    fn test_cmd_run_formats_rich_diagnostic_on_error() {
        let tmp = std::env::temp_dir().join(format!("ahsare_diag_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let bad_file = tmp.join("bad_units.ahs");
        std::fs::write(
            &bad_file,
            "fn main() -> Meter:\n    return 10 Meter + 5 Second\n",
        )
        .unwrap();

        let err = cmd_run(bad_file.to_str().unwrap(), RunOptions::default()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("error: dimension mismatch"), "got: {msg}");
        assert!(msg.contains("bad_units.ahs"), "got: {msg}");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_build_and_run_native_binary() {
        let fib_example = example_path("fib_native.ahs");
        assert!(fib_example.exists(), "examples/fib_native.ahs should exist");

        let tmp = std::env::temp_dir().join(format!("ahsare_aot_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let out_bin = tmp.join("fib_native_bin");

        cmd_build(fib_example.to_str().unwrap(), out_bin.to_str().unwrap()).unwrap();

        let actual_bin = if cfg!(windows) {
            out_bin.with_extension("exe")
        } else {
            out_bin
        };
        assert!(actual_bin.exists(), "compiled binary must exist");

        let exec_out = std::process::Command::new(&actual_bin).output().unwrap();
        assert!(
            exec_out.status.success(),
            "compiled binary failed: {}",
            String::from_utf8_lossy(&exec_out.stderr)
        );
        let stdout = String::from_utf8_lossy(&exec_out.stdout);
        assert!(
            stdout.contains("fib(10) = 55, primes(<50) = 15"),
            "unexpected native stdout: {stdout}"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_trace_and_fmt() {
        let fib_example = example_path("fib_native.ahs");
        assert!(fib_example.exists());
        cmd_trace(fib_example.to_str().unwrap()).unwrap();

        let tmp = std::env::temp_dir().join(format!("ahsare_fmt_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let fmt_file = tmp.join("messy.ahs");
        std::fs::write(
            &fmt_file,
            "fn add(a: Int, b: Int) -> Int:   \n\treturn a + b   \n\n\n",
        )
        .unwrap();

        // Dry run (stdout) leaves file untouched
        cmd_fmt(fmt_file.to_str().unwrap(), false).unwrap();
        let before = std::fs::read_to_string(&fmt_file).unwrap();
        assert!(before.contains('\t'));

        // --write overwrites in-place with canonical 4-space formatting
        cmd_fmt(fmt_file.to_str().unwrap(), true).unwrap();
        let after = std::fs::read_to_string(&fmt_file).unwrap();
        assert_eq!(after, "fn add(a: Int, b: Int) -> Int:\n    return a + b\n");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_run_and_check_load_imported_modules() {
        let dir = std::env::temp_dir().join(format!("ahsare_cli_mod_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        let main = dir.join("main.ahs");
        std::fs::write(&main, "import \"lib/geo\"\nprint(alan(3, 4))\n").unwrap();
        std::fs::write(
            dir.join("lib/geo.ahs"),
            "fn alan(w, h):\n    return w * h\n",
        )
        .unwrap();
        cmd_run(main.to_str().unwrap(), RunOptions::default()).unwrap();
        cmd_check(main.to_str().unwrap()).unwrap();
        cmd_check_json(main.to_str().unwrap(), &CheckJsonOptions::default()).unwrap();

        std::fs::write(dir.join("lib/geo.ahs"), "fn alan(w, h):\n    return w *\n").unwrap();
        let err = cmd_run(main.to_str().unwrap(), RunOptions::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("geo.ahs:2"), "{err}");
        assert!(cmd_check_json(main.to_str().unwrap(), &CheckJsonOptions::default()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cmd_sysinfo() {
        assert!(cmd_sysinfo().is_ok());
    }

    #[test]
    fn test_cmd_infer_demo_and_ahsq_roundtrip() {
        cmd_infer_opts(
            "--demo",
            &InferOptions {
                tokens: 8,
                ..InferOptions::default()
            },
        )
        .unwrap();
        cmd_infer_opts(
            "--demo",
            &InferOptions {
                tokens: 8,
                group_size: Some(32),
                ..InferOptions::default()
            },
        )
        .unwrap();

        let tmp = std::env::temp_dir().join(format!("ahsare_infer_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();

        let cfg = TransformerConfig::demo_micro();
        let st_bytes = write_demo_transformer_safetensors(&cfg);
        let st_path = tmp.join("demo_transformer.safetensors");
        let ahsq_path = tmp.join("demo_transformer.ahsq");
        std::fs::write(&st_path, &st_bytes).unwrap();

        cmd_quantize(
            st_path.to_str().unwrap(),
            Some(ahsq_path.to_str().unwrap()),
            None,
            true,
        )
        .unwrap();
        assert!(ahsq_path.exists());

        let loaded = AhsqModel::load(&std::fs::read(&ahsq_path).unwrap()).unwrap();
        assert!(loaded
            .get_preserved_tensor("model.embed_tokens.weight")
            .is_some());
        assert!(loaded.get_preserved_tensor("lm_head.weight").is_some());

        cmd_infer_opts(
            ahsq_path.to_str().unwrap(),
            &InferOptions {
                tokens: 6,
                ..InferOptions::default()
            },
        )
        .unwrap();
        cmd_infer_opts(
            ahsq_path.to_str().unwrap(),
            &InferOptions {
                tokens: 6,
                kv: KvPrecision::Int8,
                ..InferOptions::default()
            },
        )
        .unwrap();
        // int8 embedding table and LM head: quantize, then infer from the file.
        let int8_path = tmp.join("demo_int8.ahsq");
        cmd_quantize_opts(
            st_path.to_str().unwrap(),
            Some(int8_path.to_str().unwrap()),
            None,
            true,
            true,
            WeightBits::Ternary,
        )
        .unwrap();
        assert!(
            std::fs::metadata(&int8_path).unwrap().len() * 2
                < std::fs::metadata(&ahsq_path).unwrap().len()
        );
        cmd_infer_opts(
            int8_path.to_str().unwrap(),
            &InferOptions {
                tokens: 6,
                ..InferOptions::default()
            },
        )
        .unwrap();
        cmd_infer_opts(
            "--demo",
            &InferOptions {
                tokens: 4,
                int8_embeddings: true,
                ..InferOptions::default()
            },
        )
        .unwrap();
        // Reading the file into memory instead of mapping it gives the same model.
        cmd_infer_opts(
            ahsq_path.to_str().unwrap(),
            &InferOptions {
                tokens: 6,
                mmap: false,
                ..InferOptions::default()
            },
        )
        .unwrap();

        // Without the `ahsare.*` model metadata the archive has no embedded config: inference
        // refuses to guess the head count unless asked to.
        let parsed = ahsare_safetensors::SafeTensorFile::parse(&st_bytes).unwrap();
        let plain: Vec<(&str, ahsare_safetensors::TensorDType, &[usize], &[u8])> = parsed
            .tensors()
            .iter()
            .map(|t| {
                (
                    t.name.as_str(),
                    t.dtype,
                    t.shape.as_slice(),
                    parsed.tensor_raw_bytes(&t.name).unwrap(),
                )
            })
            .collect();
        let plain_st = tmp.join("plain.safetensors");
        let plain_ahsq = tmp.join("plain.ahsq");
        std::fs::write(&plain_st, ahsare_safetensors::encode_safetensors(&plain)).unwrap();
        cmd_quantize(
            plain_st.to_str().unwrap(),
            Some(plain_ahsq.to_str().unwrap()),
            None,
            true,
        )
        .unwrap();
        let err = cmd_infer_opts(
            plain_ahsq.to_str().unwrap(),
            &InferOptions {
                tokens: 4,
                ..InferOptions::default()
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("config"), "{err}");
        cmd_infer_opts(
            plain_ahsq.to_str().unwrap(),
            &InferOptions {
                tokens: 4,
                allow_inferred_config: true,
                ..InferOptions::default()
            },
        )
        .unwrap();

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_quantize_sharded_directory_and_index() {
        let tmp = std::env::temp_dir().join(format!("ahsare_sharded_cli_{}", std::process::id()));
        let shard_dir = tmp.join("shards");
        std::fs::create_dir_all(&shard_dir).unwrap();

        let index_path =
            ahsare_safetensors::write_demo_sharded_safetensors_dir(&shard_dir, 64, 128).unwrap();
        let ahsq_from_dir = tmp.join("sharded_dir.ahsq");
        let ahsq_from_index = tmp.join("sharded_index.ahsq");

        cmd_quantize(
            shard_dir.to_str().unwrap(),
            Some(ahsq_from_dir.to_str().unwrap()),
            None,
            true,
        )
        .unwrap();
        cmd_quantize(
            index_path.to_str().unwrap(),
            Some(ahsq_from_index.to_str().unwrap()),
            None,
            true,
        )
        .unwrap();

        let model_dir = AhsqModel::load(&std::fs::read(&ahsq_from_dir).unwrap()).unwrap();
        let model_idx = AhsqModel::load(&std::fs::read(&ahsq_from_index).unwrap()).unwrap();
        assert_eq!(model_dir.quantized_layers().len(), 3);
        assert_eq!(model_dir.preserved_tensors().len(), 1);
        assert_eq!(model_dir, model_idx);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn version_line_reports_version_and_commit() {
        let line = version_line();
        assert!(line.starts_with(&format!("ahsare {} (commit ", env!("CARGO_PKG_VERSION"))));
        assert!(line.ends_with(')'));
        let hash = line
            .rsplit_once("(commit ")
            .unwrap()
            .1
            .trim_end_matches(')');
        assert!(!hash.is_empty());
        assert!(
            hash == "unknown"
                || hash
                    .trim_end_matches("-dirty")
                    .chars()
                    .all(|c| c.is_ascii_hexdigit()),
            "unexpected commit string {hash}"
        );
    }

    #[test]
    fn gpu_numerics_classification_distinguishes_pass_and_out_of_tolerance() {
        assert_eq!(classify_gpu_numerics(1e-6, 0, 0), GpuVerification::Passed);
        assert!(matches!(
            classify_gpu_numerics(0.5, 0, 0),
            GpuVerification::OutOfTolerance(_)
        ));
        assert!(matches!(
            classify_gpu_numerics(0.0, 1, 0),
            GpuVerification::OutOfTolerance(_)
        ));
        assert!(matches!(
            classify_gpu_numerics(f64::NAN, 0, 0),
            GpuVerification::OutOfTolerance(_)
        ));
    }

    #[test]
    fn gpu_verdicts_map_to_exit_status() {
        assert!(finish_gpu_verification(GpuVerification::Passed, true).is_ok());
        assert!(
            finish_gpu_verification(GpuVerification::OutOfTolerance("x".into()), false).is_err()
        );
        assert!(finish_gpu_verification(GpuVerification::Skipped, false).is_ok());
        assert!(finish_gpu_verification(GpuVerification::Skipped, true).is_err());
    }

    #[test]
    fn gpu_bench_skip_is_success_unless_gpu_is_required() {
        let without = cmd_gpu_bench(2, 32, 48, false);
        let required = cmd_gpu_bench(2, 32, 48, true);
        match ahsare_gpu::probe_gpu_adapter_info() {
            None => {
                assert!(without.is_ok(), "a skip must succeed by default");
                assert!(required.is_err(), "a skip must fail with --require-gpu");
            }
            Some(_) => {
                assert_eq!(without.is_ok(), required.is_ok());
            }
        }
    }

    #[test]
    fn gpu_bench_rejects_over_budget_shapes_before_allocating() {
        // batch x dim alone is huge here (dim * hidden is within the weight cap).
        assert!(matches!(
            cmd_gpu_bench(4096, 1 << 26, 1, false),
            Err(CliError::InvalidArgs(_))
        ));
    }

    #[test]
    fn quantize_refuses_to_overwrite_its_input_and_keeps_it_intact() {
        let dir = std::env::temp_dir().join(format!("ahsare_quant_alias_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("model.safetensors");
        let bytes = ahsare_safetensors::write_demo_safetensors(16, 32);
        std::fs::write(&input, &bytes).unwrap();
        let input_s = input.to_str().unwrap();
        let err = cmd_quantize(input_s, Some(input_s), None, false).unwrap_err();
        assert!(err.to_string().contains("same file"), "{err}");
        assert_eq!(std::fs::read(&input).unwrap(), bytes);
        // A hard link to the input is the same file too.
        let link = dir.join("alias.ahsq");
        std::fs::hard_link(&input, &link).unwrap();
        assert!(cmd_quantize(input_s, Some(link.to_str().unwrap()), None, false).is_err());
        assert_eq!(std::fs::read(&input).unwrap(), bytes);
        // A distinct output works and leaves no temp files behind.
        let out = dir.join("out.ahsq");
        cmd_quantize(input_s, Some(out.to_str().unwrap()), None, false).unwrap();
        assert!(out.is_file());
        assert!(!std::fs::read_dir(&dir).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains(".tmp-")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
