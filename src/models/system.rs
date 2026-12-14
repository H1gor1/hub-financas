//! Tabelas de sistema: auditoria, execuções de jobs e configurações.

use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AuditAction {
    Insert,
    Update,
    SoftDelete,
    Restore,
    Delete,
}

/// Escrito só pelo trigger `audit_row_change()`; o app apenas lê.
#[model(table = "audit_log")]
pub struct AuditLog {
    pub id: i64,
    pub table_name: String,
    pub record_id: i64,
    pub action: AuditAction,
    pub field: Option<String>,
    pub old_value: Option<serde_json::Value>,
    pub new_value: Option<serde_json::Value>,
    pub actor: String,
    pub origin: String,
    pub created_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Running,
    Succeeded,
    Failed,
}

#[model]
pub struct JobRun {
    pub id: i64,
    pub job: String,
    #[default]
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    #[default]
    pub status: JobStatus,
    pub error: Option<String>,
    #[default]
    pub stats: serde_json::Value,
}

#[model]
pub struct Setting {
    pub id: i64,
    pub key: String,
    pub value: serde_json::Value,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
