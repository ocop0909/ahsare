mod bench;
mod commands;
mod context;
mod cost;
mod edit;
mod exclusions;
mod gpu_run;
mod hand_over;
mod look;
mod pkg;
mod project_memory;
mod publish;
mod repl;
mod rule;
mod run_auto;
mod slim;
mod tape;
#[cfg(test)]
mod text_tests;
mod tool_demo;
mod toolrun;
mod tools;
mod verify;
mod way_back;

/// Memory for values. Small blocks (a value's list, a tuple, a text, a map entry) come from
/// mimalloc, whose free lists are per thread and short: a program that makes and drops
/// millions of them, or makes them on one core and drops them on another, spends far less
/// in the allocator. Large blocks (a growing list or map) stay with the system's allocator,
/// which grows them without copying. A block is given back to the one it came from: both
/// sides go by its size, which is the same in every call about it.
#[cfg(not(target_arch = "wasm32"))]
mod memory {
    use std::alloc::{GlobalAlloc, Layout, System};

    const SMALL: usize = 512;

    pub(crate) struct Split;

    // SAFETY: every call goes to the allocator the block's size picks; a block that
    // crosses the line on `realloc` is moved by hand.
    unsafe impl GlobalAlloc for Split {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if layout.size() <= SMALL {
                unsafe { mimalloc::MiMalloc.alloc(layout) }
            } else {
                unsafe { System.alloc(layout) }
            }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            if layout.size() <= SMALL {
                unsafe { mimalloc::MiMalloc.alloc_zeroed(layout) }
            } else {
                unsafe { System.alloc_zeroed(layout) }
            }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            if layout.size() <= SMALL {
                unsafe { mimalloc::MiMalloc.dealloc(ptr, layout) }
            } else {
                unsafe { System.dealloc(ptr, layout) }
            }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            match (layout.size() <= SMALL, new_size <= SMALL) {
                (true, true) => unsafe { mimalloc::MiMalloc.realloc(ptr, layout, new_size) },
                (false, false) => unsafe { System.realloc(ptr, layout, new_size) },
                _ => {
                    // SAFETY: the caller promises `new_size` rounded to `align` fits.
                    let new =
                        unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
                    let to = unsafe { self.alloc(new) };
                    if !to.is_null() {
                        unsafe {
                            std::ptr::copy_nonoverlapping(ptr, to, layout.size().min(new_size));
                            self.dealloc(ptr, layout);
                        }
                    }
                    to
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[global_allocator]
static ALLOC: memory::Split = memory::Split;

/// Stack for the CLI's work: what the interpreter's limits need (see `ahsare_lang::stack`),
/// far more than Windows' 1 MiB main-thread stack. This is only reserved address space, pages
/// are committed as they are touched.
const CLI_STACK_BYTES: usize = ahsare_lang::stack::PROFILE_STACK_BYTES;

fn main() {
    let worker = std::thread::Builder::new()
        .name("main".into())
        .stack_size(CLI_STACK_BYTES)
        .spawn(|| {
            ahsare_lang::stack::declare_stack(CLI_STACK_BYTES);
            cli_main()
        });
    match worker.map(|h| h.join()) {
        Ok(Ok(())) => {}
        // A panic was already reported by the panic hook; exit like a panicking main would.
        Ok(Err(_)) => std::process::exit(101),
        // No thread could be created: run on the main thread's own stack.
        Err(_) => cli_main(),
    }
}

/// `ahsare -c "..."`, `ahsare -`, `ahsare py ..` and `ahsare file.py`, written as the `run`
/// command they are. A program that is no file is kept for `run` to find under its name.
fn with_inline_program(mut args: Vec<String>) -> Vec<String> {
    let Some(first) = args.get(1).cloned() else {
        return args;
    };
    let python = first == "py";
    if python {
        args.remove(1);
        if args.len() < 2 {
            args.push("-".into());
        }
    } else if first == "run" {
        // `ahsare run - ..`, `ahsare run -c ".." ..`.
        if args.get(2).is_some_and(|a| a == "-" || a == "-c") {
            args.remove(1);
        } else {
            return args;
        }
    }
    let (name, text, used) = match args[1].as_str() {
        "-c" => {
            let Some(text) = args.get(2).cloned() else {
                eprintln!("Error: '-c' needs a program: ahsare -c \"print(1 + 1)\"");
                std::process::exit(1);
            };
            ("-c", text, 2)
        }
        "-" => {
            let mut text = String::new();
            if let Err(e) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text) {
                eprintln!("Error: the program on standard input cannot be read: {e}");
                std::process::exit(1);
            }
            ("<stdin>", text, 1)
        }
        file => {
            let path = std::path::Path::new(file);
            let program = path
                .extension()
                .is_some_and(|e| e == "ahs" || e.eq_ignore_ascii_case("py"));
            if !(python || program && path.is_file()) {
                return args;
            }
            let text = match std::fs::read_to_string(path) {
                Ok(text) if python => text,
                // Not named `.py`: the file itself, with `run` reading and reporting it.
                _ => {
                    let rest = args.split_off(2);
                    args.insert(1, "run".into());
                    args.push("--".into());
                    args.extend(rest);
                    return args;
                }
            };
            commands::set_inline_program(file, text, true);
            let rest = args.split_off(2);
            args.insert(1, "run".into());
            args.push("--".into());
            args.extend(rest);
            return args;
        }
    };
    commands::set_inline_program(name, text, python);
    let rest = args.split_off(1 + used);
    let mut out = vec![args[0].clone(), "run".into(), name.into(), "--".into()];
    out.extend(rest);
    out
}

fn cli_main() {
    let mut args: Vec<String> = std::env::args().collect();
    way_back::take_way(&mut args);
    let args = with_inline_program(args);

    if args.len() < 2 {
        commands::print_short_help();
        std::process::exit(0);
    }

    let cmd = &args[1];
    let result = match cmd.as_str() {
        "--help" | "-h" | "help" => {
            if args.get(2).is_some_and(|a| a == "all") {
                commands::print_help();
            } else {
                commands::print_short_help();
            }
            Ok(())
        }
        "version" | "--version" | "-v" => {
            match args.get(2).map(String::as_str) {
                None => commands::print_version(),
                Some("--json") => commands::print_capabilities(),
                Some(other) => {
                    eprintln!("Error: Unexpected argument '{other}' for 'version'");
                    std::process::exit(1);
                }
            }
            Ok(())
        }
        "run" => {
            run_auto::set_proofs_used(true);
            let mut jit = false;
            let mut require_jit = false;
            let mut show_return = true;
            let mut engine = None;
            let mut caught = false;
            let mut gpu_matmul = false;
            let mut file = None;
            // Tool scripts (docs/DESIGN_V13.md): any of these options sends the run there.
            let mut tool_run = toolrun::ToolRun::default();
            let mut with_tools = false;
            let mut rest = args[2..].iter();
            let mut plain: Vec<&String> = Vec::new();
            // What follows the file and is no option of `run` is the program's own command
            // line (`sys.argv`); everything after a `--` is, whatever it looks like.
            let mut program_args: Vec<String> = Vec::new();
            while let Some(arg) = rest.next() {
                match arg.as_str() {
                    "--sandbox" => {
                        tool_run.sandbox = true;
                        with_tools = true;
                    }
                    "--tool-pipe" => {
                        tool_run.pipe = true;
                        with_tools = true;
                    }
                    "--tools" | "--plan" | "--apply" | "--writes" | "--record" | "--replay" => {
                        let Some(value) = rest.next() else {
                            eprintln!("Error: '{arg}' needs a value");
                            std::process::exit(1);
                        };
                        with_tools = true;
                        match arg.as_str() {
                            "--tools" => tool_run.config = Some(value.into()),
                            "--plan" => tool_run.plan_out = Some(value.into()),
                            "--apply" => tool_run.apply = Some(value.into()),
                            "--record" => tool_run.record = Some(value.into()),
                            "--replay" => tool_run.replay = Some(value.into()),
                            _ => match tools::Writes::parse(value) {
                                Some(w) => tool_run.writes = Some(w),
                                None => {
                                    eprintln!("Error: '--writes' is allow, plan or deny");
                                    std::process::exit(1);
                                }
                            },
                        }
                    }
                    "--" => {
                        program_args.extend(rest.by_ref().cloned());
                    }
                    _ => plain.push(arg),
                }
            }
            for arg in plain {
                match arg.as_str() {
                    "--gpu-matmul" => gpu_matmul = true,
                    "--jit" => jit = true,
                    "--require-jit" => {
                        jit = true;
                        require_jit = true;
                    }
                    "--interp" | "--native" => {
                        let asked = if arg == "--native" {
                            run_auto::Engine::Native
                        } else {
                            run_auto::Engine::Interpreter
                        };
                        if engine.is_some_and(|e| e != asked) {
                            eprintln!("Error: '--interp' and '--native' cannot be used together");
                            std::process::exit(1);
                        }
                        engine = Some(asked);
                    }
                    "--no-return-value" => show_return = false,
                    "--no-contracts" => run_auto::set_contracts_checked(false),
                    "--all-checks" => run_auto::set_proofs_used(false),
                    "--caught" => {
                        caught = true;
                        ahsare_lang::set_caught_reported(true)
                    }
                    other if file.is_none() => file = Some(other),
                    other if !other.starts_with('-') || other.parse::<f64>().is_ok() => {
                        program_args.push(other.to_string())
                    }
                    other => {
                        eprintln!("Error: Unexpected argument '{other}' for 'run' (the program's own arguments go after `--`)");
                        std::process::exit(1);
                    }
                }
            }
            let Some(file) = file else {
                eprintln!("Error: Missing <file.ahs> argument for 'run'");
                commands::print_short_help();
                std::process::exit(1);
            };
            let opts = commands::RunOptions {
                show_return,
                require_jit,
            };
            let tools_env = std::env::var_os("AHSARE_TOOLS").filter(|v| !v.is_empty());
            let with_tools = with_tools || (!jit && tools_env.is_some());
            if gpu_matmul
                && (engine == Some(run_auto::Engine::Native)
                    || jit
                    || with_tools
                    || way_back::active())
            {
                eprintln!("Error: --gpu-matmul requires a plain interpreted run");
                std::process::exit(1);
            }
            if engine == Some(run_auto::Engine::Native) && (jit || caught || with_tools) {
                eprintln!(
                    "Error: '--native' cannot be used with {}",
                    if jit {
                        "'--jit'"
                    } else if caught {
                        "'--caught'"
                    } else {
                        "tools or '--sandbox' (such a run uses the interpreter)"
                    }
                );
                std::process::exit(1);
            }
            if with_tools {
                if !program_args.is_empty() {
                    eprintln!("Error: a run with tools or '--sandbox' takes no arguments of its own (found '{}')", program_args[0]);
                    std::process::exit(1);
                }
            } else {
                // The command line and standard input are the program's in a plain run.
                let mut argv = vec![file.to_string()];
                argv.append(&mut program_args);
                ahsare_lang::set_program_args(Some(argv));
            }
            if way_back::active() && (with_tools || jit) {
                eprintln!("Error: 'plan' and 'atomic' take a plain run: no tools, no '--sandbox', no '--jit'");
                std::process::exit(1);
            }
            if way_back::active() {
                engine = Some(run_auto::Engine::Interpreter);
            }
            if with_tools {
                if jit {
                    eprintln!("Error: a run with tools or '--sandbox' uses the interpreter; leave out '--jit'");
                    std::process::exit(1);
                }
                // A tape alone is a run without servers, whatever AHSARE_TOOLS names.
                if tool_run.config.is_none() && !tool_run.pipe && tool_run.replay.is_none() {
                    tool_run.config = tools_env.map(Into::into);
                }
                tool_run.show_return = show_return;
                toolrun::cmd_run_tools(file, tool_run)
            } else if gpu_matmul {
                gpu_run::run(file, opts)
            } else if jit {
                commands::cmd_run_jit(file, opts)
            } else if caught {
                // Only the interpreter knows what a `try` took.
                run_auto::cmd_run(file, opts, run_auto::Engine::Interpreter)
            } else {
                run_auto::cmd_run(file, opts, engine.unwrap_or(run_auto::Engine::Auto))
            }
        }
        // Started by `ahsare run` to keep the proved lines of a program it ran with every
        // check (see `run_auto.rs`).
        "__prove-cache" => run_auto::cmd_prove_cache(),
        // Started by `ahsare run` to build a program beside itself (see `run_auto.rs`).
        "__build-cache" => {
            run_auto::set_proofs_used(true);
            let mut file = None;
            for arg in &args[2..] {
                match arg.as_str() {
                    "--no-contracts" => run_auto::set_contracts_checked(false),
                    "--all-checks" => run_auto::set_proofs_used(false),
                    other => file = Some(other),
                }
            }
            match file {
                Some(file) => run_auto::cmd_build_cache(file),
                None => Ok(()),
            }
        }
        "guard" => way_back::cmd_guard(&args[2..]),
        "slim" => slim::cmd_slim(&args[2..]),
        "look" => look::cmd_look(&args[2..]),
        "choices" | "fill" => context::choices(&args[2..], args[1] == "fill"),
        "compare" => exclusions::compare(&args[2..]),
        "agent" => project_memory::agent::command(&args[2..]),
        "local" => project_memory::intent::local::command(&args[2..]),
        "intent" => project_memory::intent::command(&args[2..]),
        "tokens" => project_memory::agent::tokens(&args[2..]),
        "goal" => project_memory::change::goal(&args[2..]),
        "migrate" => project_memory::migrate::command(&args[2..]),
        "team" => project_memory::workflow::team(&args[2..]),
        "behavior" => project_memory::workflow::behavior(&args[2..]),
        "change" => project_memory::change::command(&args[2..]),
        "never" => exclusions::command(&args[2..]),
        "context" | "delta" => context::command(&args[1..]),
        "memory" => project_memory::command(&args[2..]),
        "cost" => cost::command(&args[2..]),
        "edit" => edit::cmd_edit(&args[2..]),
        "do" => way_back::cmd_do(&args[2..]),
        "undo" => way_back::cmd_undo(&args[2..], false),
        "redo" => way_back::cmd_undo(&args[2..], true),
        "apply" => way_back::cmd_apply(&args[2..]),
        "history" => way_back::cmd_history(&args[2..]),
        "cache" => match args.get(2).map(String::as_str) {
            None => run_auto::cmd_cache(false),
            Some("clear") if args.len() == 3 => run_auto::cmd_cache(true),
            Some(other) => {
                eprintln!("Error: Unexpected argument '{other}' for 'cache' (use `ahsare cache` or `ahsare cache clear`)");
                std::process::exit(1);
            }
        },
        "check" => {
            let mut json = false;
            let mut opts = commands::CheckJsonOptions::default();
            let mut file = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--json" => json = true,
                    "--native" => opts.native = true,
                    "--since" | "--max-errors" | "--save-report" if i + 1 >= args.len() => {
                        eprintln!("Error: '{}' needs a value", args[i]);
                        std::process::exit(1);
                    }
                    "--since" => {
                        i += 1;
                        opts.since = Some(args[i].clone());
                    }
                    "--save-report" => {
                        i += 1;
                        opts.save_report = Some(args[i].clone());
                    }
                    "--max-errors" => {
                        i += 1;
                        opts.max_errors = match args[i].parse::<usize>() {
                            Ok(n) if n > 0 => n,
                            _ => {
                                eprintln!("Error: --max-errors needs a positive integer");
                                std::process::exit(1);
                            }
                        };
                    }
                    other if file.is_none() => file = Some(other.to_string()),
                    other => {
                        eprintln!("Error: Unexpected argument '{other}' for 'check'");
                        std::process::exit(1);
                    }
                }
                i += 1;
            }
            let file = match file {
                Some(f) => f,
                None => require_arg(&args, args.len(), "check", "<file.ahs> [--json]").to_string(),
            };
            if json {
                commands::cmd_check_json(&file, &opts)
            } else {
                commands::cmd_check(&file)
            }
        }
        "verify" => {
            let mut opts = verify::VerifyOptions {
                cases: String::new(),
                engine: verify::Engine::Interpreter,
                timeout_ms: verify::DEFAULT_TIMEOUT_MS,
                since: None,
                save_report: None,
            };
            let mut file = None;
            let mut i = 2;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    // The record is always JSON; the flag is accepted for symmetry with `check`.
                    "--json" => {}
                    "--cases" | "--engine" | "--timeout-ms" | "--since" | "--save-report"
                        if i + 1 >= args.len() =>
                    {
                        eprintln!("Error: '{flag}' needs a value");
                        std::process::exit(1);
                    }
                    "--cases" | "--engine" | "--timeout-ms" | "--since" | "--save-report" => {
                        i += 1;
                        let value = args[i].clone();
                        match flag {
                            "--cases" => opts.cases = value,
                            "--since" => opts.since = Some(value),
                            "--save-report" => opts.save_report = Some(value),
                            "--engine" => {
                                opts.engine = verify::Engine::parse(&value).unwrap_or_else(|| {
                                    eprintln!("Error: --engine is 'interpreter' or 'native', not '{value}'");
                                    std::process::exit(1);
                                })
                            }
                            _ => {
                                opts.timeout_ms = match value.parse::<u64>() {
                                    Ok(n) if n > 0 => n,
                                    _ => {
                                        eprintln!("Error: --timeout-ms needs a positive integer");
                                        std::process::exit(1);
                                    }
                                }
                            }
                        }
                    }
                    other if file.is_none() && !other.starts_with("--") => {
                        file = Some(other.to_string())
                    }
                    other => {
                        eprintln!("Error: Unexpected argument '{other}' for 'verify'");
                        std::process::exit(1);
                    }
                }
                i += 1;
            }
            let Some(file) = file else {
                eprintln!("Error: Missing <file.ahs> argument for 'verify'");
                std::process::exit(1);
            };
            if opts.cases.is_empty() {
                eprintln!("Error: 'verify' needs --cases <cases.json>");
                std::process::exit(1);
            }
            verify::cmd_verify(&file, &opts)
        }
        "rule" => {
            if args.get(2).map(String::as_str) != Some("dedup") {
                eprintln!("Error: 'rule' supports one operation: ahsare rule dedup <examples.json> [--decision d.json] [--emit DIR]");
                std::process::exit(1);
            }
            let mut opts = rule::RuleOptions {
                examples: String::new(),
                decision: None,
                emit: None,
            };
            let mut i = 3;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    "--json" => {}
                    "--decision" | "--emit" if i + 1 >= args.len() => {
                        eprintln!("Error: '{flag}' needs a value");
                        std::process::exit(1);
                    }
                    "--decision" => {
                        i += 1;
                        opts.decision = Some(args[i].clone());
                    }
                    "--emit" => {
                        i += 1;
                        opts.emit = Some(args[i].clone());
                    }
                    other if opts.examples.is_empty() && !other.starts_with("--") => {
                        opts.examples = other.to_string()
                    }
                    other => {
                        eprintln!("Error: Unexpected argument '{other}' for 'rule dedup'");
                        std::process::exit(1);
                    }
                }
                i += 1;
            }
            if opts.examples.is_empty() {
                eprintln!("Error: Missing <examples.json> argument for 'rule dedup'");
                std::process::exit(1);
            }
            rule::cmd_rule(&opts)
        }
        "profile" => {
            println!("{}", ahsare_lang::limits::describe());
            Ok(())
        }
        "guide" => {
            if args.get(2).is_some_and(|a| a == "--short") {
                print!("{}", ahsare_lang::SHORT_REFERENCE);
            } else {
                print!("{}", ahsare_lang::QUICK_REFERENCE);
            }
            Ok(())
        }
        "skill" => commands::cmd_skill(&args[2..]),
        "build" => {
            run_auto::set_proofs_used(true);
            let mut file_path = None;
            let mut out_path = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "-o" | "--out" => {
                        if i + 1 < args.len() {
                            out_path = Some(args[i + 1].clone());
                            i += 2;
                        } else {
                            eprintln!("Error: Missing value for {}", args[i]);
                            std::process::exit(1);
                        }
                    }
                    "--no-contracts" => {
                        ahsare_lang::set_contracts_checked(false);
                        i += 1;
                    }
                    "--all-checks" => {
                        run_auto::set_proofs_used(false);
                        i += 1;
                    }
                    other => {
                        if file_path.is_none() {
                            file_path = Some(other.to_string());
                        } else {
                            eprintln!("Error: Unexpected argument '{other}' for 'build'");
                            std::process::exit(1);
                        }
                        i += 1;
                    }
                }
            }
            let file = match file_path {
                Some(f) => f,
                None => {
                    eprintln!("Error: Missing source file argument for 'build'");
                    commands::print_short_help();
                    std::process::exit(1);
                }
            };
            let out = match out_path {
                Some(o) => o,
                None => {
                    eprintln!("Error: Missing -o <out> argument for 'build'");
                    commands::print_short_help();
                    std::process::exit(1);
                }
            };
            commands::cmd_build(&file, &out)
        }
        "test" => {
            let mut json = false;
            let mut opts = ahsare_lang::TestOptions::default();
            let mut file = None;
            let mut i = 2;
            while i < args.len() {
                let number = |i: usize| -> u64 {
                    match args.get(i + 1).and_then(|v| v.parse::<u64>().ok()) {
                        Some(n) if n >= 1 => n,
                        _ => {
                            eprintln!("Error: '{}' needs an integer >= 1", args[i]);
                            std::process::exit(1);
                        }
                    }
                };
                match args[i].as_str() {
                    "--json" => json = true,
                    "--seed" => {
                        opts.seed = number(i);
                        i += 1;
                    }
                    "--calls" => {
                        opts.calls = number(i) as usize;
                        i += 1;
                    }
                    "--steps" => {
                        opts.steps = number(i);
                        i += 1;
                    }
                    other if file.is_none() => file = Some(other.to_string()),
                    other => {
                        eprintln!("Error: Unexpected argument '{other}' for 'test'");
                        std::process::exit(1);
                    }
                }
                i += 1;
            }
            let file = match file {
                Some(f) => f,
                None => require_arg(&args, args.len(), "test", "<file.ahs> [--json]").to_string(),
            };
            commands::cmd_test(&file, &opts, json)
        }
        "prove" => {
            let mut json = false;
            let mut strict = false;
            let mut fix = false;
            let mut opts = ahsare_lang::ProveOptions::default();
            let mut file = None;
            let mut i = 2;
            while i < args.len() {
                let number = |i: usize| -> u64 {
                    match args.get(i + 1).and_then(|v| v.parse::<u64>().ok()) {
                        Some(n) if n >= 1 => n,
                        _ => {
                            eprintln!("Error: '{}' needs an integer >= 1", args[i]);
                            std::process::exit(1);
                        }
                    }
                };
                match args[i].as_str() {
                    "--json" => json = true,
                    "--strict" => strict = true,
                    "--faults" => opts.faults = true,
                    "--fix" => {
                        fix = true;
                        opts.faults = true;
                    }
                    "--seed" => {
                        opts.test.seed = number(i);
                        i += 1;
                    }
                    "--calls" => {
                        opts.test.calls = number(i) as usize;
                        i += 1;
                    }
                    "--steps" => {
                        opts.test.steps = number(i);
                        i += 1;
                    }
                    other if file.is_none() => file = Some(other.to_string()),
                    other => {
                        eprintln!("Error: Unexpected argument '{other}' for 'prove'");
                        std::process::exit(1);
                    }
                }
                i += 1;
            }
            let file = match file {
                Some(f) => f,
                None => require_arg(&args, args.len(), "prove", "<file.ahs> [--json]").to_string(),
            };
            commands::cmd_prove(&file, &opts, json, strict, fix)
        }
        "trace" => {
            let file = require_arg(&args, 2, "trace", "<file.ahs>");
            commands::cmd_trace(file)
        }
        "fmt" => {
            let mut file_path = None;
            let mut write = false;
            for arg in &args[2..] {
                match arg.as_str() {
                    "--write" | "-w" => write = true,
                    other if file_path.is_none() => file_path = Some(other.to_string()),
                    other => {
                        eprintln!("Error: Unexpected argument '{other}' for 'fmt'");
                        std::process::exit(1);
                    }
                }
            }
            let file = match file_path {
                Some(f) => f,
                None => {
                    eprintln!("Error: Missing file argument for 'fmt'");
                    commands::print_short_help();
                    std::process::exit(1);
                }
            };
            commands::cmd_fmt(&file, write)
        }
        "repl" => commands::cmd_repl(),
        "kernel-check" | "ai-check" => {
            let file = require_arg(&args, 2, cmd, "<file.ahs>");
            commands::cmd_kernel_check(file)
        }
        "gpu-emit" => {
            let mut file_path = None;
            let mut target = None;
            let mut out_path = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--target" | "-t" => {
                        if i + 1 < args.len() {
                            target = Some(args[i + 1].clone());
                            i += 2;
                        } else {
                            eprintln!("Error: Missing value for --target");
                            std::process::exit(1);
                        }
                    }
                    "-o" | "--out" => {
                        if i + 1 < args.len() {
                            out_path = Some(args[i + 1].clone());
                            i += 2;
                        } else {
                            eprintln!("Error: Missing value for -o");
                            std::process::exit(1);
                        }
                    }
                    other => {
                        if file_path.is_none() {
                            file_path = Some(other.to_string());
                        } else {
                            eprintln!("Error: Unexpected argument '{other}' for 'gpu-emit'");
                            std::process::exit(1);
                        }
                        i += 1;
                    }
                }
            }
            let file = match file_path {
                Some(f) => f,
                None => {
                    eprintln!("Error: Missing source file argument for 'gpu-emit'");
                    commands::print_short_help();
                    std::process::exit(1);
                }
            };
            let tgt = target.unwrap_or_else(|| "wgsl".to_string());
            commands::cmd_gpu_emit(&file, &tgt, out_path.as_deref())
        }
        "gpu-bench" => {
            let (mut batch, mut dim, mut hidden) = (8usize, 256usize, 512usize);
            let require_gpu = args[2..].iter().any(|a| a == "--require-gpu")
                || std::env::var("AHSARE_REQUIRE_GPU").is_ok_and(|v| v == "1");
            let rest: Vec<String> = args[2..]
                .iter()
                .filter(|a| a.as_str() != "--require-gpu")
                .cloned()
                .collect();
            parse_usize_flags(
                &rest,
                "gpu-bench",
                &mut [
                    ("--batch", &mut batch),
                    ("--dim", &mut dim),
                    ("--hidden", &mut hidden),
                ],
            );
            commands::cmd_gpu_bench(batch, dim, hidden, require_gpu)
        }
        "sysinfo" => commands::cmd_sysinfo(),
        "infer" => {
            let mut target_arg: Option<String> = None;
            let mut tokens: usize = 12;
            let mut group_size: Option<usize> = None;
            let mut allow_inferred_config = false;
            let mut mmap = true;
            let mut int8_embeddings = false;
            let mut kv = ahsare_safetensors::KvPrecision::F32;
            let mut tokenizer: Option<String> = None;
            let mut prompt: Option<String> = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--tokens" => {
                        if i + 1 < args.len() {
                            match args[i + 1].parse::<usize>() {
                                Ok(n) if n >= 1 => tokens = n,
                                _ => {
                                    eprintln!(
                                        "Error: Invalid --tokens '{}' (expected integer >= 1)",
                                        args[i + 1]
                                    );
                                    std::process::exit(1);
                                }
                            }
                            i += 2;
                        } else {
                            eprintln!("Error: Missing value for --tokens");
                            std::process::exit(1);
                        }
                    }
                    "--group-size" => {
                        if i + 1 < args.len() {
                            match args[i + 1].parse::<usize>() {
                                Ok(n) if n >= 1 => group_size = Some(n),
                                _ => {
                                    eprintln!(
                                        "Error: Invalid --group-size '{}' (expected integer >= 1)",
                                        args[i + 1]
                                    );
                                    std::process::exit(1);
                                }
                            }
                            i += 2;
                        } else {
                            eprintln!("Error: Missing value for --group-size");
                            std::process::exit(1);
                        }
                    }
                    "--allow-inferred-config" => {
                        allow_inferred_config = true;
                        i += 1;
                    }
                    "--tokenizer" | "--prompt" => {
                        let Some(value) = args.get(i + 1) else {
                            eprintln!("Error: Missing value for {}", args[i]);
                            std::process::exit(1);
                        };
                        if args[i] == "--tokenizer" {
                            tokenizer = Some(value.clone());
                        } else {
                            prompt = Some(value.clone());
                        }
                        i += 2;
                    }
                    "--no-mmap" => {
                        mmap = false;
                        i += 1;
                    }
                    "--int8-embeddings" => {
                        int8_embeddings = true;
                        i += 1;
                    }
                    "--kv" => match args
                        .get(i + 1)
                        .and_then(|v| ahsare_safetensors::KvPrecision::parse(v))
                    {
                        Some(p) => {
                            kv = p;
                            i += 2;
                        }
                        None => {
                            eprintln!("Error: --kv expects f32 or int8");
                            std::process::exit(1);
                        }
                    },
                    "--demo" | "demo" => {
                        if target_arg.is_none() {
                            target_arg = Some("--demo".to_string());
                        } else {
                            eprintln!("Error: Unexpected extra argument '{}'", args[i]);
                            std::process::exit(1);
                        }
                        i += 1;
                    }
                    other => {
                        if other.starts_with('-') {
                            eprintln!("Error: Unknown flag '{other}' for 'infer'");
                            std::process::exit(1);
                        }
                        if target_arg.is_none() {
                            target_arg = Some(other.to_string());
                        } else {
                            eprintln!("Error: Unexpected argument '{other}' for 'infer'");
                            std::process::exit(1);
                        }
                        i += 1;
                    }
                }
            }
            let target = target_arg.unwrap_or_else(|| "--demo".to_string());
            commands::cmd_infer_opts(
                &target,
                &commands::InferOptions {
                    tokens,
                    group_size,
                    allow_inferred_config,
                    kv,
                    mmap,
                    int8_embeddings,
                    tokenizer,
                    prompt,
                },
            )
        }
        "tokenize" => {
            let add_special = !args[2..].iter().any(|a| a == "--no-special");
            let positional: Vec<&String> = args[2..]
                .iter()
                .filter(|a| a.as_str() != "--no-special")
                .collect();
            if let Some(flag) = positional.iter().find(|a| a.starts_with("--")) {
                eprintln!("Error: Unknown flag '{flag}' for 'tokenize'");
                std::process::exit(1);
            }
            let (Some(tokenizer_path), Some(text)) = (positional.first(), positional.get(1)) else {
                eprintln!("Error: 'tokenize' expects <tokenizer.json> \"text\"");
                commands::print_short_help();
                std::process::exit(1);
            };
            if positional.len() > 2 {
                eprintln!(
                    "Error: Unexpected argument '{}' for 'tokenize'",
                    positional[2]
                );
                std::process::exit(1);
            }
            commands::cmd_tokenize(tokenizer_path, text, add_special)
        }
        "quantize" => {
            let mut target_arg: Option<String> = None;
            let mut out_path: Option<String> = None;
            let mut group_size: Option<usize> = None;
            let mut preserve_sensitive = false;
            let mut int8_embeddings = false;
            let mut bits = ahsare_safetensors::WeightBits::Ternary;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "-o" | "--out" => {
                        if i + 1 < args.len() {
                            out_path = Some(args[i + 1].clone());
                            i += 2;
                        } else {
                            eprintln!("Error: Missing value for {}", args[i]);
                            std::process::exit(1);
                        }
                    }
                    "--group-size" => {
                        if i + 1 < args.len() {
                            match args[i + 1].parse::<usize>() {
                                Ok(n) if n >= 1 => group_size = Some(n),
                                _ => {
                                    eprintln!(
                                        "Error: Invalid --group-size '{}' (expected integer >= 1)",
                                        args[i + 1]
                                    );
                                    std::process::exit(1);
                                }
                            }
                            i += 2;
                        } else {
                            eprintln!("Error: Missing value for --group-size");
                            std::process::exit(1);
                        }
                    }
                    "--preserve-sensitive" => {
                        preserve_sensitive = true;
                        i += 1;
                    }
                    "--int8-embeddings" => {
                        int8_embeddings = true;
                        i += 1;
                    }
                    "--bits" => {
                        match args
                            .get(i + 1)
                            .and_then(|v| ahsare_safetensors::WeightBits::parse(v))
                        {
                            Some(b) => bits = b,
                            None => {
                                eprintln!(
                                    "Error: --bits expects 1.58, 4 or 8, got '{}'",
                                    args.get(i + 1).map(String::as_str).unwrap_or("")
                                );
                                std::process::exit(1);
                            }
                        }
                        i += 2;
                    }
                    "--demo" | "demo" => {
                        if target_arg.is_none() {
                            target_arg = Some("--demo".to_string());
                        } else {
                            eprintln!("Error: Unexpected extra argument '{}'", args[i]);
                            std::process::exit(1);
                        }
                        i += 1;
                    }
                    other => {
                        if other.starts_with('-') {
                            eprintln!("Error: Unknown flag '{other}' for 'quantize'");
                            std::process::exit(1);
                        }
                        if target_arg.is_none() {
                            target_arg = Some(other.to_string());
                        } else {
                            eprintln!("Error: Unexpected argument '{other}' for 'quantize'");
                            std::process::exit(1);
                        }
                        i += 1;
                    }
                }
            }
            let target = target_arg.unwrap_or_else(|| "--demo".to_string());
            commands::cmd_quantize_opts(
                &target,
                out_path.as_deref(),
                group_size,
                preserve_sensitive,
                int8_embeddings,
                bits,
            )
        }
        "inspect" => {
            let file = require_arg(&args, 2, "inspect", "<model.ahsq>");
            commands::cmd_inspect(file)
        }
        "bench" => {
            let mut config = bench::BenchConfig::default();
            parse_usize_flags(
                &args[2..],
                "bench",
                &mut [
                    ("--batch", &mut config.batch),
                    ("--dim", &mut config.dim),
                    ("--hidden", &mut config.hidden),
                    ("--rank", &mut config.rank),
                    ("--iters", &mut config.iters),
                ],
            );
            commands::cmd_bench(&config)
        }
        "mcp" if args.get(2).is_some_and(|a| a == "--demo") => {
            match tool_demo::DemoOptions::parse(&args[3..]) {
                Ok(options) => tool_demo::serve(&options),
                Err(e) => Err(commands::CliError::InvalidArgs(e)),
            }
        }
        "mcp" if args.get(2).is_some_and(|a| a == "--tools") => {
            toolrun::cmd_gateway(args.get(3).map(String::as_str))
        }
        "mcp" if args.get(2).is_some_and(|a| a == "--allow-apply") => {
            project_memory::change::mcp(&args[3..])
        }
        "mcp" => commands::cmd_mcp(),
        "tools" => toolrun::cmd_tools(&args[2..]),
        "pkg" => pkg::cmd_pkg(&args[2..]).map(|out| print!("{out}")),
        unknown => {
            eprintln!("Error: Unknown command '{unknown}'");
            commands::print_short_help();
            std::process::exit(1);
        }
    };

    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn require_arg<'a>(args: &'a [String], idx: usize, cmd: &str, expected: &str) -> &'a str {
    match args.get(idx) {
        Some(val) => val.as_str(),
        None => {
            eprintln!("Error: Missing {expected} argument for '{cmd}'");
            commands::print_short_help();
            std::process::exit(1);
        }
    }
}

/// Parses `--name <positive integer>` flags for `cmd`, exiting with a usage error on an
/// unknown flag, a missing value, or a value that is not an integer >= 1.
fn parse_usize_flags(rest: &[String], cmd: &str, flags: &mut [(&str, &mut usize)]) {
    let mut i = 0;
    while i < rest.len() {
        let name = rest[i].as_str();
        let Some((_, slot)) = flags.iter_mut().find(|(flag, _)| *flag == name) else {
            eprintln!("Error: Unknown argument '{name}' for '{cmd}'");
            std::process::exit(1);
        };
        let Some(raw) = rest.get(i + 1) else {
            eprintln!("Error: Missing value for {name}");
            std::process::exit(1);
        };
        match raw.parse::<usize>() {
            Ok(n) if n >= 1 => **slot = n,
            _ => {
                eprintln!("Error: Invalid {name} '{raw}' (expected integer >= 1)");
                std::process::exit(1);
            }
        }
        i += 2;
    }
}
