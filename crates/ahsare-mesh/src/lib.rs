//! Planetary mesh compute, route table, and LINQ query engine.

pub use ahsare_ast::{CapabilityMask, NodeHash};
use thiserror::Error;

/// Errors that can occur within the mesh operations and routing.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum MeshError {
    #[error("insufficient honest nodes available for redundancy (required: {required}, available: {available})")]
    InsufficientHonestNodes { required: usize, available: usize },

    #[error("route not found for method {method:?} and path '{path}'")]
    RouteNotFound { method: HttpMethod, path: String },

    #[error("capability denied: caller lacks required capability mask {required}")]
    CapabilityDenied { required: CapabilityMask },

    #[error("quorum failed: agreement not reached among executing nodes (majority required: {required}, achieved: {achieved})")]
    QuorumFailed { required: usize, achieved: usize },
}

// ============================================================================
// 1. LINQ Query Engine (`QueryEngine`)
// ============================================================================

/// A data record for LINQ-style querying.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryRecord {
    pub id: u64,
    pub label: String,
    pub amount_cents: i64,
    pub active: bool,
}

/// LINQ Query Engine implementation.
pub struct QueryEngine;

impl QueryEngine {
    /// Filters records where `amount_cents >= min_cents` and (if `only_active` is true) `active == true`,
    /// then sorts them in descending order by `amount_cents` (with tie-breaking by `id` descending).
    pub fn filter_sort_desc(
        records: &[QueryRecord],
        min_cents: i64,
        only_active: bool,
    ) -> Vec<QueryRecord> {
        let mut filtered: Vec<QueryRecord> = records
            .iter()
            .filter(|r| {
                r.amount_cents >= min_cents && (!only_active || r.active)
            })
            .cloned()
            .collect();

        filtered.sort_by(|a, b| {
            b.amount_cents
                .cmp(&a.amount_cents)
                .then_with(|| b.id.cmp(&a.id))
        });

        filtered
    }

    /// Computes the sum of `amount_cents` across a slice of records.
    pub fn sum_cents(records: &[QueryRecord]) -> i64 {
        records.iter().map(|r| r.amount_cents).sum()
    }
}

// ============================================================================
// 2. Built-in Framework-Free Route Matcher (`RouteTable`)
// ============================================================================

/// HTTP method representation for route matching.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum HttpMethod {
    Get,
    Post,
    Stream,
}

/// Route definition containing method, path, and required capabilities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteDef {
    pub method: HttpMethod,
    pub path: String,
    pub required_caps: CapabilityMask,
}

/// Framework-free route table and capability authorization matcher.
#[derive(Clone, Debug, Default)]
pub struct RouteTable {
    routes: Vec<RouteDef>,
}

impl RouteTable {
    /// Creates a new empty [`RouteTable`].
    pub fn new() -> Self {
        Self { routes: Vec::new() }
    }

    /// Registers a new route definition.
    pub fn register(&mut self, route: RouteDef) {
        // Replace existing route with same method and path if present
        if let Some(existing) = self
            .routes
            .iter_mut()
            .find(|r| r.method == route.method && r.path == route.path)
        {
            *existing = route;
        } else {
            self.routes.push(route);
        }
    }

    /// Authorizes dispatch for a given HTTP method and path against caller capabilities.
    pub fn authorize_dispatch(
        &self,
        method: HttpMethod,
        path: &str,
        caller_caps: CapabilityMask,
    ) -> Result<(), MeshError> {
        let route = self
            .routes
            .iter()
            .find(|r| r.method == method && r.path == path)
            .cloned()
            .ok_or_else(|| MeshError::RouteNotFound {
                method,
                path: path.to_string(),
            })?;

        if !caller_caps.contains(route.required_caps) {
            return Err(MeshError::CapabilityDenied {
                required: route.required_caps,
            });
        }

        Ok(())
    }
}

// ============================================================================
// 3. Planetary P2P Compute Mesh (`PlanetaryMesh`)
// ============================================================================

/// A node participating in the planetary compute mesh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshNode {
    pub id: String,
    pub max_watts: u32,
    pub honest: bool,
    pub quarantined: bool,
}

/// A task submitted for distributed execution across the mesh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshTask {
    pub fn_hash: NodeHash,
    pub input_a: i64,
    pub input_b: i64,
    pub redundancy: usize,
    pub max_watts: u32,
}

/// Report produced after successful distributed execution and quorum verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshExecutionReport {
    pub verified_output: i64,
    pub proof_hash: NodeHash,
    pub participating_nodes: Vec<String>,
    pub quarantined_byzantine_nodes: Vec<String>,
    pub total_watts: u32,
}

/// Planetary P2P Compute Mesh managing nodes and decentralized quorum execution.
#[derive(Clone, Debug, Default)]
pub struct PlanetaryMesh {
    pub nodes: Vec<MeshNode>,
}

impl PlanetaryMesh {
    /// Creates a new empty [`PlanetaryMesh`].
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    /// Adds or replaces a node in the mesh network.
    pub fn register_node(&mut self, node: MeshNode) {
        if let Some(existing) = self.nodes.iter_mut().find(|n| n.id == node.id) {
            *existing = node;
        } else {
            self.nodes.push(node);
        }
    }

    /// Returns a reference to all registered nodes.
    pub fn nodes(&self) -> &[MeshNode] {
        &self.nodes
    }

    /// Returns mutable reference to internal nodes.
    pub fn nodes_mut(&mut self) -> &mut Vec<MeshNode> {
        &mut self.nodes
    }

    /// Executes a task distributed across eligible mesh nodes with quorum verification and Byzantine quarantine.
    pub fn execute_distributed<F>(
        &mut self,
        task: &MeshTask,
        compute: F,
    ) -> Result<MeshExecutionReport, MeshError>
    where
        F: Fn(i64, i64) -> i64,
    {
        // 1. Select eligible non-quarantined nodes within task.max_watts
        let eligible_indices: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.quarantined && n.max_watts >= task.max_watts)
            .map(|(idx, _)| idx)
            .collect();

        if eligible_indices.len() < task.redundancy {
            return Err(MeshError::InsufficientHonestNodes {
                required: task.redundancy,
                available: eligible_indices.len(),
            });
        }

        // Pick the first `redundancy` eligible nodes
        let chosen_indices = &eligible_indices[..task.redundancy];

        let mut participating_nodes = Vec::new();
        let mut total_watts = 0u32;
        // Map output value -> list of node IDs producing that output
        let mut results_map: std::collections::HashMap<i64, Vec<String>> =
            std::collections::HashMap::new();

        // Collect outputs first without holding immutable borrows over self.nodes during iteration
        let mut execution_details = Vec::new();

        for &idx in chosen_indices {
            let node = &self.nodes[idx];
            participating_nodes.push(node.id.clone());
            total_watts += node.max_watts;

            let output = if node.honest {
                compute(task.input_a, task.input_b)
            } else {
                compute(task.input_a, task.input_b) ^ 0xDEAD
            };

            results_map.entry(output).or_default().push(node.id.clone());
            execution_details.push((idx, node.id.clone(), output));
        }

        // 2. Determine quorum majority
        let majority_threshold = (task.redundancy / 2) + 1;

        let mut winning_output: Option<i64> = None;
        let mut max_count = 0;

        for (&output, nodes) in &results_map {
            if nodes.len() > max_count {
                max_count = nodes.len();
                winning_output = Some(output);
            }
        }

        let verified_output = winning_output.ok_or_else(|| MeshError::QuorumFailed {
            required: majority_threshold,
            achieved: 0,
        })?;

        if max_count < majority_threshold {
            return Err(MeshError::QuorumFailed {
                required: majority_threshold,
                achieved: max_count,
            });
        }

        // 3. Automatically quarantine dissenting / Byzantine nodes
        let mut quarantined_byzantine_nodes = Vec::new();

        for (idx, node_id, output) in execution_details {
            if output != verified_output {
                self.nodes[idx].quarantined = true;
                quarantined_byzantine_nodes.push(node_id);
            }
        }

        // 4. Compute BLAKE3 proof hash of execution report
        let mut hasher = blake3::Hasher::new();
        hasher.update(&verified_output.to_le_bytes());
        hasher.update(task.fn_hash.as_bytes());
        for node_id in &participating_nodes {
            hasher.update(node_id.as_bytes());
        }
        let proof_hash = NodeHash::from(*hasher.finalize().as_bytes());

        Ok(MeshExecutionReport {
            verified_output,
            proof_hash,
            participating_nodes,
            quarantined_byzantine_nodes,
            total_watts,
        })
    }
}

// ============================================================================
// 4. Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_query_engine_filtering_sorting_sum() {
        let records = vec![
            QueryRecord {
                id: 1,
                label: "Alpha".to_string(),
                amount_cents: 500,
                active: true,
            },
            QueryRecord {
                id: 2,
                label: "Beta".to_string(),
                amount_cents: 1200,
                active: false,
            },
            QueryRecord {
                id: 3,
                label: "Gamma".to_string(),
                amount_cents: 1200,
                active: true,
            },
            QueryRecord {
                id: 4,
                label: "Delta".to_string(),
                amount_cents: 300,
                active: true,
            },
        ];

        // Filter active only, min_cents 500
        let filtered = QueryEngine::filter_sort_desc(&records, 500, true);
        assert_eq!(filtered.len(), 2);
        // Sorted descending by amount_cents (1200), tie-broken by id descending (3 then 1)
        assert_eq!(filtered[0].id, 3);
        assert_eq!(filtered[0].amount_cents, 1200);
        assert_eq!(filtered[1].id, 1);
        assert_eq!(filtered[1].amount_cents, 500);

        // Sum cents of filtered
        let sum = QueryEngine::sum_cents(&filtered);
        assert_eq!(sum, 1700);
    }

    #[test]
    fn test_route_table_authorization() {
        let mut routes = RouteTable::new();
        routes.register(RouteDef {
            method: HttpMethod::Get,
            path: "/health".to_string(),
            required_caps: CapabilityMask::PURE,
        });
        routes.register(RouteDef {
            method: HttpMethod::Post,
            path: "/execute".to_string(),
            required_caps: CapabilityMask::NET | CapabilityMask::ENCLAVE,
        });

        // Test route not found
        let err = routes
            .authorize_dispatch(HttpMethod::Get, "/missing", CapabilityMask::PURE)
            .unwrap_err();
        assert!(matches!(err, MeshError::RouteNotFound { .. }));

        // Test health dispatch (PURE req, PURE caller) -> OK
        assert!(routes
            .authorize_dispatch(HttpMethod::Get, "/health", CapabilityMask::PURE)
            .is_ok());

        // Test execute dispatch with insufficient caps -> CapabilityDenied
        let err = routes
            .authorize_dispatch(
                HttpMethod::Post,
                "/execute",
                CapabilityMask::NET,
            )
            .unwrap_err();
        assert!(matches!(err, MeshError::CapabilityDenied { .. }));

        // Test execute dispatch with sufficient caps -> OK
        assert!(routes
            .authorize_dispatch(
                HttpMethod::Post,
                "/execute",
                CapabilityMask::NET | CapabilityMask::ENCLAVE | CapabilityMask::FS,
            )
            .is_ok());
    }

    #[test]
    fn test_planetary_mesh_byzantine_quarantine() {
        let mut mesh = PlanetaryMesh::new();
        mesh.register_node(MeshNode {
            id: "node-1".to_string(),
            max_watts: 100,
            honest: true,
            quarantined: false,
        });
        mesh.register_node(MeshNode {
            id: "node-2".to_string(),
            max_watts: 100,
            honest: true,
            quarantined: false,
        });
        mesh.register_node(MeshNode {
            id: "node-3".to_string(),
            max_watts: 100,
            honest: false, // Byzantine node!
            quarantined: false,
        });

        let task = MeshTask {
            fn_hash: NodeHash::from_blake3(b"add_fn"),
            input_a: 10,
            input_b: 32,
            redundancy: 3,
            max_watts: 50,
        };

        let report = mesh
            .execute_distributed(&task, |a, b| a + b)
            .expect("execution succeeds with quorum majority (2 honest vs 1 dishonest)");

        assert_eq!(report.verified_output, 42);
        assert_eq!(report.participating_nodes.len(), 3);
        assert_eq!(report.quarantined_byzantine_nodes, vec!["node-3".to_string()]);
        assert_eq!(report.total_watts, 300);

        // Verify node-3 is now quarantined in the mesh
        let node3 = mesh.nodes.iter().find(|n| n.id == "node-3").unwrap();
        assert!(node3.quarantined);

        // Subsequent execution requiring redundancy 2 should fail due to insufficient honest nodes (node-3 quarantined, only 2 left, or if redundancy=3 fails)
        let task2 = MeshTask {
            fn_hash: NodeHash::from_blake3(b"add_fn"),
            input_a: 1,
            input_b: 1,
            redundancy: 3,
            max_watts: 50,
        };
        let err = mesh.execute_distributed(&task2, |a, b| a + b).unwrap_err();
        assert!(matches!(err, MeshError::InsufficientHonestNodes { .. }));
    }
}
