//! Unit tests for `ahsare-polyglot`.

use crate::{ForeignEcosystem, ForeignImport, PolyglotError, PolyglotSandbox};
use ahsare_ast::CapabilityMask;

#[test]
fn ecosystem_labels_cover_all_variants() {
    let cases = [
        (ForeignEcosystem::C, "C"),
        (ForeignEcosystem::Cpp, "C++"),
        (ForeignEcosystem::Rust, "Rust"),
        (ForeignEcosystem::Python, "Python"),
        (ForeignEcosystem::Npm, "npm"),
        (ForeignEcosystem::Jvm, "JVM"),
        (ForeignEcosystem::DotNet, ".NET"),
        (ForeignEcosystem::Swift, "Swift"),
        (ForeignEcosystem::Go, "Go"),
    ];
    for (eco, expected) in cases {
        assert_eq!(eco.label(), expected);
        assert_eq!(eco.to_string(), expected);
    }
}

#[test]
fn registers_polyglot_packages_and_allows_safe_calls() {
    let mut sandbox = PolyglotSandbox::new();
    sandbox.register_import(ForeignImport {
        ecosystem: ForeignEcosystem::Python,
        package: "numpy".to_string(),
        alias: "np".to_string(),
        allowed_caps: CapabilityMask::PURE,
    });
    sandbox.register_import(ForeignImport {
        ecosystem: ForeignEcosystem::Rust,
        package: "nalgebra".to_string(),
        alias: "na".to_string(),
        allowed_caps: CapabilityMask::ACCEL,
    });
    sandbox.register_import(ForeignImport {
        ecosystem: ForeignEcosystem::Cpp,
        package: "eigen".to_string(),
        alias: "eig".to_string(),
        allowed_caps: CapabilityMask::CLOCK,
    });
    sandbox.register_import(ForeignImport {
        ecosystem: ForeignEcosystem::Npm,
        package: "lodash".to_string(),
        alias: "ld".to_string(),
        allowed_caps: CapabilityMask::PURE,
    });

    assert_eq!(sandbox.imports().len(), 4);

    let py_res = sandbox
        .invoke_guarded("np", "dot", CapabilityMask::PURE)
        .expect("pure python call should succeed");
    assert!(py_res.contains("Python"));
    assert!(py_res.contains("numpy::dot"));

    let rs_res = sandbox
        .invoke_guarded("na", "svd", CapabilityMask::ACCEL)
        .expect("allowed ACCEL rust call should succeed");
    assert!(rs_res.contains("Rust"));
    assert!(rs_res.contains("nalgebra::svd"));

    let cpp_res = sandbox
        .invoke_guarded("eig", "solve", CapabilityMask::PURE)
        .expect("pure subset of CLOCK should succeed");
    assert!(cpp_res.contains("C++"));

    let npm_res = sandbox
        .invoke_guarded("ld", "clamp", CapabilityMask::PURE)
        .expect("pure npm call should succeed");
    assert!(npm_res.contains("npm"));
}

#[test]
fn rejects_unauthorized_net_and_fs_escalation() {
    let mut sandbox = PolyglotSandbox::new();
    sandbox.register_import(ForeignImport {
        ecosystem: ForeignEcosystem::Python,
        package: "requests".to_string(),
        alias: "req".to_string(),
        allowed_caps: CapabilityMask::CLOCK,
    });
    sandbox.register_import(ForeignImport {
        ecosystem: ForeignEcosystem::Npm,
        package: "left-pad".to_string(),
        alias: "lpad".to_string(),
        allowed_caps: CapabilityMask::PURE,
    });

    let net_err = sandbox
        .invoke_guarded("req", "get", CapabilityMask::NET)
        .expect_err("NET escalation must be rejected");
    assert_eq!(
        net_err,
        PolyglotError::SandboxViolation {
            alias: "req".to_string(),
            attempted: CapabilityMask::NET,
            allowed: CapabilityMask::CLOCK,
        }
    );

    let fs_err = sandbox
        .invoke_guarded("lpad", "readFile", CapabilityMask::FS | CapabilityMask::NET)
        .expect_err("FS | NET escalation must be rejected");
    assert_eq!(
        fs_err,
        PolyglotError::SandboxViolation {
            alias: "lpad".to_string(),
            attempted: CapabilityMask::FS | CapabilityMask::NET,
            allowed: CapabilityMask::PURE,
        }
    );
}

#[test]
fn rejects_unknown_import_alias() {
    let sandbox = PolyglotSandbox::new();
    let err = sandbox
        .invoke_guarded("missing", "fn", CapabilityMask::PURE)
        .expect_err("unregistered alias should fail");
    assert_eq!(err, PolyglotError::UnknownImport("missing".to_string()));
}

#[test]
fn generates_bridge_stubs_for_all_ecosystems() {
    let ecosystems = [
        ForeignEcosystem::C,
        ForeignEcosystem::Cpp,
        ForeignEcosystem::Rust,
        ForeignEcosystem::Python,
        ForeignEcosystem::Npm,
        ForeignEcosystem::Jvm,
        ForeignEcosystem::DotNet,
        ForeignEcosystem::Swift,
        ForeignEcosystem::Go,
    ];

    for ecosystem in ecosystems {
        let import = ForeignImport {
            ecosystem,
            package: "fastmath".to_string(),
            alias: "fm".to_string(),
            allowed_caps: CapabilityMask::PURE,
        };
        let stub = PolyglotSandbox::generate_bridge_stub(&import);
        assert!(stub.contains(ecosystem.label()));
        assert!(stub.contains("fastmath"));
        assert!(stub.contains("fm"));
        assert!(stub.contains("PURE"));
    }
}
