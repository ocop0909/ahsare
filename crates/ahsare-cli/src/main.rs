mod commands;

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.len() < 2 {
        commands::print_help();
        std::process::exit(0);
    }

    let cmd = &args[1];
    let result = match cmd.as_str() {
        "--help" | "-h" => {
            commands::print_help();
            Ok(())
        }
        "version" | "--version" | "-v" => {
            commands::print_version();
            Ok(())
        }
        "new" => {
            if args.len() < 3 {
                eprintln!("Error: Missing directory argument for 'new'");
                commands::print_help();
                std::process::exit(1);
            }
            commands::cmd_new(&args[2])
        }
        "check" => {
            if args.len() < 3 {
                eprintln!("Error: Missing file argument for 'check'");
                commands::print_help();
                std::process::exit(1);
            }
            commands::cmd_check(&args[2])
        }
        "run" => {
            if args.len() < 3 {
                eprintln!("Error: Missing file argument for 'run'");
                commands::print_help();
                std::process::exit(1);
            }
            commands::cmd_run(&args[2])
        }
        "build" => {
            // ahsare build <file.ahs> --target <target> -o <out>
            let mut file_path = None;
            let mut target = None;
            let mut out_path = None;

            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--target" => {
                        if i + 1 < args.len() {
                            target = Some(args[i + 1].clone());
                            i += 2;
                        } else {
                            return eprintln!("Error: Missing value for --target");
                        }
                    }
                    "-o" => {
                        if i + 1 < args.len() {
                            out_path = Some(args[i + 1].clone());
                            i += 2;
                        } else {
                            return eprintln!("Error: Missing value for -o");
                        }
                    }
                    other => {
                        if file_path.is_none() {
                            file_path = Some(other.to_string());
                        }
                        i += 1;
                    }
                }
            }

            let file = match file_path {
                Some(f) => f,
                None => {
                    eprintln!("Error: Missing source file argument for 'build'");
                    commands::print_help();
                    std::process::exit(1);
                }
            };
            let tgt = match target {
                Some(t) => t,
                None => {
                    eprintln!("Error: Missing --target argument for 'build'");
                    std::process::exit(1);
                }
            };
            let out = match out_path {
                Some(o) => o,
                None => {
                    eprintln!("Error: Missing -o argument for 'build'");
                    std::process::exit(1);
                }
            };

            commands::cmd_build(&file, &tgt, &out)
        }
        "inspect" => {
            // ahsare inspect <file.ahsr> [--lang tr|en]
            if args.len() < 3 {
                eprintln!("Error: Missing file argument for 'inspect'");
                commands::print_help();
                std::process::exit(1);
            }
            let file = &args[2];
            let mut lang = "en";
            let mut i = 3;
            while i < args.len() {
                if args[i] == "--lang" && i + 1 < args.len() {
                    lang = &args[i + 1];
                    i += 2;
                } else {
                    i += 1;
                }
            }
            commands::cmd_inspect(file, lang)
        }
        "test" => {
            if args.len() < 3 {
                eprintln!("Error: Missing directory argument for 'test'");
                commands::print_help();
                std::process::exit(1);
            }
            commands::cmd_test(&args[2])
        }
        "export" => {
            // ahsare export <file.ahs> --target <android|ios|webgpu|mcu|llvm-native> -o <out_dir_or_bin>
            let mut file_path = None;
            let mut target = None;
            let mut out_path = None;

            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--target" => {
                        if i + 1 < args.len() {
                            target = Some(args[i + 1].clone());
                            i += 2;
                        } else {
                            return eprintln!("Error: Missing value for --target");
                        }
                    }
                    "-o" => {
                        if i + 1 < args.len() {
                            out_path = Some(args[i + 1].clone());
                            i += 2;
                        } else {
                            return eprintln!("Error: Missing value for -o");
                        }
                    }
                    other => {
                        if file_path.is_none() {
                            file_path = Some(other.to_string());
                        }
                        i += 1;
                    }
                }
            }

            let file = match file_path {
                Some(f) => f,
                None => {
                    eprintln!("Error: Missing source file argument for 'export'");
                    commands::print_help();
                    std::process::exit(1);
                }
            };
            let tgt = match target {
                Some(t) => t,
                None => {
                    eprintln!("Error: Missing --target argument for 'export'");
                    std::process::exit(1);
                }
            };
            let out = match out_path {
                Some(o) => o,
                None => {
                    eprintln!("Error: Missing -o argument for 'export'");
                    std::process::exit(1);
                }
            };

            commands::cmd_export(&file, &tgt, &out)
        }
        "serve" => {
            // ahsare serve <file.ahs> [--port 8080]
            let mut file_path = None;
            let mut port: u16 = 8080;

            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--port" | "-p" => {
                        if i + 1 < args.len() {
                            match args[i + 1].parse::<u16>() {
                                Ok(p) => port = p,
                                Err(_) => {
                                    eprintln!("Error: Invalid port '{}'", args[i + 1]);
                                    std::process::exit(1);
                                }
                            }
                            i += 2;
                        } else {
                            eprintln!("Error: Missing value for --port");
                            std::process::exit(1);
                        }
                    }
                    other => {
                        if file_path.is_none() {
                            file_path = Some(other.to_string());
                        } else {
                            eprintln!("Error: Unexpected argument '{}' for 'serve'", other);
                            std::process::exit(1);
                        }
                        i += 1;
                    }
                }
            }

            let file = match file_path {
                Some(f) => f,
                None => {
                    eprintln!("Error: Missing source file argument for 'serve'");
                    commands::print_help();
                    std::process::exit(1);
                }
            };

            commands::cmd_serve(&file, port)
        }
        "bench" => {
            commands::cmd_bench()
        }
        "ai-check" => {
            if args.len() < 3 {
                eprintln!("Error: Missing file argument for 'ai-check'");
                commands::print_help();
                std::process::exit(1);
            }
            commands::cmd_ai_check(&args[2])
        }
        "gpu-emit" => {
            // ahsare gpu-emit <file.ahs> --target wgsl|cuda [-o out]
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
                    "-o" => {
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
                        }
                        i += 1;
                    }
                }
            }
            let file = match file_path {
                Some(f) => f,
                None => {
                    eprintln!("Error: Missing source file argument for 'gpu-emit'");
                    commands::print_help();
                    std::process::exit(1);
                }
            };
            let tgt = target.unwrap_or_else(|| "wgsl".to_string());
            commands::cmd_gpu_emit(&file, &tgt, out_path.as_deref())
        }
        "gpu-bench" => {
            commands::cmd_gpu_bench()
        }
        "quantize" => {
            let arg = args.get(2).map(String::as_str).unwrap_or("--demo");
            commands::cmd_quantize(arg)
        }
        "mcp" => {
            commands::cmd_mcp()
        }
        unknown => {
            eprintln!("Error: Unknown command '{}'", unknown);
            commands::print_help();
            std::process::exit(1);
        }
    };

    if let Err(e) = result {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}
