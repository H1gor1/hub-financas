//! Quem fez a mudança: o trigger `audit_row_change()` lê estes valores da transação atual.

use laravel::db::{self, Transaction};

use crate::models::Origin;

/// Marca o autor e a origem das escritas desta transação (vale só até o commit/rollback).
///
/// Chame logo depois de abrir a transação, antes de qualquer INSERT/UPDATE/DELETE:
/// `db::transaction(async |tx| { audit::set_actor(tx, "higor", Origin::Manual).await?; ... })`.
pub async fn set_actor(tx: &mut Transaction<'_>, actor: &str, origin: Origin) -> laravel::Result<()> {
    let origin = origin.as_str();
    db::query!(
        tx,
        "SELECT set_config('app.actor', {actor}, true), set_config('app.origin', {origin}, true)"
    )
    .statement()
    .await?;
    Ok(())
}
