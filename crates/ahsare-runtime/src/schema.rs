//! Zero-downtime schema diffing and record migration utilities.

use std::collections::BTreeMap;

use crate::error::RuntimeError;

/// Supported field value types in an Ahsare schema definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldType {
    /// Signed 64-bit integer.
    Int64,
    /// IEEE-754 64-bit floating-point number.
    Float64,
    /// Boolean flag (`true` / `false`).
    Bool,
    /// UTF-8 string value.
    Text,
    /// Fixed-precision USD monetary amount.
    Usd,
}

/// Definition of a single field within a schema version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldDef {
    /// Field name.
    pub name: String,
    /// Declared field type.
    pub ty: FieldType,
    /// Default serialized value used when migrating existing records.
    pub default_val: String,
}

impl FieldDef {
    /// Creates a new [`FieldDef`].
    pub fn new(name: impl Into<String>, ty: FieldType, default_val: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ty,
            default_val: default_val.into(),
        }
    }
}

/// A single structural change between two schema versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldChange {
    /// A new field was added to the schema.
    Added(FieldDef),
    /// An existing field was removed from the schema.
    Removed(String),
    /// An existing field changed its declared type.
    TypeChanged {
        /// Name of the modified field.
        name: String,
        /// Previous field type.
        from: FieldType,
        /// New field type.
        to: FieldType,
    },
}

/// Computes schema diffs and migrates serialized records across schema versions.
#[derive(Debug, Clone, Copy, Default)]
pub struct SchemaMigrator;

impl SchemaMigrator {
    /// Computes the ordered list of [`FieldChange`]s required to evolve `old` into `new`.
    pub fn diff_schemas(old: &[FieldDef], new: &[FieldDef]) -> Vec<FieldChange> {
        let old_map: BTreeMap<&str, &FieldDef> =
            old.iter().map(|def| (def.name.as_str(), def)).collect();
        let new_map: BTreeMap<&str, &FieldDef> =
            new.iter().map(|def| (def.name.as_str(), def)).collect();

        let mut changes = Vec::new();

        for old_def in old {
            match new_map.get(old_def.name.as_str()) {
                None => changes.push(FieldChange::Removed(old_def.name.clone())),
                Some(new_def) if new_def.ty != old_def.ty => {
                    changes.push(FieldChange::TypeChanged {
                        name: old_def.name.clone(),
                        from: old_def.ty,
                        to: new_def.ty,
                    });
                }
                Some(_) => {}
            }
        }

        for new_def in new {
            if !old_map.contains_key(new_def.name.as_str()) {
                changes.push(FieldChange::Added(new_def.clone()));
            }
        }

        changes
    }

    /// Migrates `old_record` by applying `changes`, preserving unaffected fields,
    /// inserting default values for added fields, and dropping removed fields.
    pub fn migrate_record(
        old_record: &BTreeMap<String, String>,
        changes: &[FieldChange],
    ) -> BTreeMap<String, String> {
        let mut migrated = old_record.clone();

        for change in changes {
            match change {
                FieldChange::Removed(name) => {
                    migrated.remove(name);
                }
                FieldChange::Added(def) => {
                    migrated
                        .entry(def.name.clone())
                        .or_insert_with(|| def.default_val.clone());
                }
                FieldChange::TypeChanged { name, from, to } => {
                    if let Some(existing) = migrated.get_mut(name) {
                        *existing = convert_field_value(existing, *from, *to);
                    }
                }
            }
        }

        migrated
    }

    /// Validates that all fields required by `schema` are present in `record`.
    pub fn validate_record(
        record: &BTreeMap<String, String>,
        schema: &[FieldDef],
    ) -> Result<(), RuntimeError> {
        for field in schema {
            if !record.contains_key(&field.name) {
                return Err(RuntimeError::FieldMissing(field.name.clone()));
            }
        }
        Ok(())
    }
}

fn convert_field_value(val: &str, from: FieldType, to: FieldType) -> String {
    match (from, to) {
        (FieldType::Bool, FieldType::Int64) => match val {
            "true" => "1".to_string(),
            "false" => "0".to_string(),
            _ => val.to_string(),
        },
        (FieldType::Int64, FieldType::Bool) => val
            .parse::<i64>()
            .map(|n| (n != 0).to_string())
            .unwrap_or_else(|_| val.to_string()),
        (FieldType::Float64, FieldType::Int64) => val
            .parse::<f64>()
            .map(|f| (f as i64).to_string())
            .unwrap_or_else(|_| val.to_string()),
        _ => val.to_string(),
    }
}
