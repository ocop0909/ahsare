//! Capability-sandboxed foreign ecosystem registry and ABI bridge stub generator.

use crate::PolyglotError;
use ahsare_ast::CapabilityMask;
use std::fmt;

/// Supported foreign language ecosystems and package managers for Ahsare FFI bridges.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug)]
pub enum ForeignEcosystem {
    /// Native C ABI (`extern "C"`).
    C,
    /// C++ native ABI (`extern "C"` wrapper / cxx bridge).
    Cpp,
    /// Rust crate ABI (`#[no_mangle] extern "C"`).
    Rust,
    /// Python runtime / PyO3 / ctypes bridge.
    Python,
    /// Node.js / npm package via N-API / Wasm sandbox.
    Npm,
    /// Java / JVM bytecode via JNI bridge.
    Jvm,
    /// .NET / CLR assembly via P/Invoke bridge.
    DotNet,
    /// Swift native ABI via `@_cdecl` bridge.
    Swift,
    /// Go package via cgo `//export` bridge.
    Go,
}

impl ForeignEcosystem {
    /// Returns the human-readable canonical label for this foreign ecosystem.
    pub fn label(&self) -> &'static str {
        match self {
            Self::C => "C",
            Self::Cpp => "C++",
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::Npm => "npm",
            Self::Jvm => "JVM",
            Self::DotNet => ".NET",
            Self::Swift => "Swift",
            Self::Go => "Go",
        }
    }
}

impl fmt::Display for ForeignEcosystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Declaration of a foreign package imported into an Ahsare capability sandbox.
#[derive(Clone, Eq, PartialEq, Hash, Debug)]
pub struct ForeignImport {
    /// Target foreign ecosystem.
    pub ecosystem: ForeignEcosystem,
    /// Package, crate, or shared library identifier.
    pub package: String,
    /// Local Ahsare module/alias bound to this import.
    pub alias: String,
    /// Maximum capability bitmask granted to calls routed through this import.
    pub allowed_caps: CapabilityMask,
}

/// Capability-enforcing sandbox for registering and invoking foreign ecosystem packages.
#[derive(Clone, Debug, Default)]
pub struct PolyglotSandbox {
    imports: Vec<ForeignImport>,
}

impl PolyglotSandbox {
    /// Creates an empty [`PolyglotSandbox`] with no registered foreign imports.
    pub fn new() -> Self {
        Self {
            imports: Vec::new(),
        }
    }

    /// Registers a foreign import in the sandbox, updating any existing entry with the same alias.
    pub fn register_import(&mut self, import: ForeignImport) {
        if let Some(existing) = self.imports.iter_mut().find(|i| i.alias == import.alias) {
            *existing = import;
        } else {
            self.imports.push(import);
        }
    }

    /// Invokes `symbol` on the registered import `alias` after verifying `required_caps`
    /// are contained within `import.allowed_caps`.
    pub fn invoke_guarded(
        &self,
        alias: &str,
        symbol: &str,
        required_caps: CapabilityMask,
    ) -> Result<String, PolyglotError> {
        let import = self
            .imports
            .iter()
            .find(|i| i.alias == alias)
            .ok_or_else(|| PolyglotError::UnknownImport(alias.to_string()))?;

        let missing = required_caps.missing_from(import.allowed_caps);
        if !missing.is_pure() {
            return Err(PolyglotError::SandboxViolation {
                alias: import.alias.clone(),
                attempted: required_caps,
                allowed: import.allowed_caps,
            });
        }

        Ok(format!(
            "[sandbox:{}:{}] {}::{} (caps: {})",
            import.ecosystem.label(),
            import.alias,
            import.package,
            symbol,
            required_caps
        ))
    }

    /// Generates readable Ahsare/ABI sandbox bridge stub code for `import`.
    pub fn generate_bridge_stub(import: &ForeignImport) -> String {
        let eco = import.ecosystem.label();
        let pkg = &import.package;
        let alias = &import.alias;
        let caps = import.allowed_caps;

        let target_stub = match import.ecosystem {
            ForeignEcosystem::C => format!(
                "// C ABI header stub for `{pkg}`\n\
                 #include <stdint.h>\n\
                 int64_t ahsare_bridge_{alias}_entry(int64_t arg0, int64_t arg1);"
            ),
            ForeignEcosystem::Cpp => format!(
                "// C++ ABI bridge stub for `{pkg}`\n\
                 #include <cstdint>\n\
                 extern \"C\" int64_t ahsare_bridge_{alias}_entry(int64_t arg0, int64_t arg1);"
            ),
            ForeignEcosystem::Rust => format!(
                "// Rust FFI bridge stub for crate `{pkg}`\n\
                 #[no_mangle]\n\
                 pub extern \"C\" fn ahsare_bridge_{alias}_entry(arg0: i64, arg1: i64) -> i64 {{\n\
                     let _ = (arg0, arg1);\n\
                     0\n\
                 }}"
            ),
            ForeignEcosystem::Python => format!(
                "# Python sandboxed bridge stub for `{pkg}`\n\
                 import {pkg} as _{alias}\n\
                 def ahsare_bridge_{alias}_entry(arg0: int, arg1: int) -> int:\n\
                     return 0"
            ),
            ForeignEcosystem::Npm => format!(
                "// npm / Node-API sandbox bridge stub for `{pkg}`\n\
                 import * as _{alias} from \"{pkg}\";\n\
                 export function ahsareBridge_{alias}Entry(arg0: number, arg1: number): number {{\n\
                     return 0;\n\
                 }}"
            ),
            ForeignEcosystem::Jvm => format!(
                "// JVM JNI sandbox bridge stub for `{pkg}`\n\
                 public final class AhsareBridge_{alias} {{\n\
                     public static native long entry(long arg0, long arg1);\n\
                 }}"
            ),
            ForeignEcosystem::DotNet => format!(
                "// .NET P/Invoke sandbox bridge stub for `{pkg}`\n\
                 using System.Runtime.InteropServices;\n\
                 public static partial class AhsareBridge_{alias} {{\n\
                     [LibraryImport(\"{pkg}\")]\n\
                     public static partial long Entry(long arg0, long arg1);\n\
                 }}"
            ),
            ForeignEcosystem::Swift => format!(
                "// Swift @_cdecl sandbox bridge stub for `{pkg}`\n\
                 import {pkg}\n\
                 @_cdecl(\"ahsare_bridge_{alias}_entry\")\n\
                 public func ahsareBridge_{alias}Entry(_ arg0: Int64, _ arg1: Int64) -> Int64 {{\n\
                     return 0\n\
                 }}"
            ),
            ForeignEcosystem::Go => format!(
                "// Go cgo sandbox bridge stub for `{pkg}`\n\
                 package main\n\
                 import \"C\"\n\
                 //export ahsare_bridge_{alias}_entry\n\
                 func ahsare_bridge_{alias}_entry(arg0 int64, arg1 int64) int64 {{\n\
                     return 0\n\
                 }}"
            ),
        };

        format!(
            "// Ahsare Polyglot Sandbox Bridge\n\
             // Ecosystem: {eco} | Package: {pkg} | Alias: {alias} | Allowed Caps: {caps}\n\
             // ahsare import foreign({eco}) \"{pkg}\" as {alias} uses [{caps}]\n\
             {target_stub}\n"
        )
    }

    /// Returns a slice of all foreign imports currently registered in this sandbox.
    pub fn imports(&self) -> &[ForeignImport] {
        &self.imports
    }
}
