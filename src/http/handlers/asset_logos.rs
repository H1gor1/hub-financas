//! Serve logos de ativos armazenadas localmente, sempre atrás do middleware do proxy.

use laravel::prelude::*;
use laravel::storage::{self, NotFound};

use crate::models::Asset;
use crate::services::logos;

pub async fn show(asset: Asset) -> laravel::Result<Response> {
    if asset.deleted_at.is_some() || !logos::supports_logo(asset.class) {
        return Err(laravel::abort(404));
    }
    let Some(path) = asset.logo_path.as_deref() else {
        return Err(laravel::abort(404));
    };
    let Some(content_type) = logos::content_type_for_path(path) else {
        return Err(laravel::abort(404));
    };

    let bytes = match storage::disk(logos::LOGO_DISK)?
        .get_with_limit(path, logos::MAX_LOGO_BYTES as u64)
        .await
    {
        Ok(bytes) => bytes,
        Err(error) if error.is::<NotFound>() => return Err(laravel::abort(404)),
        Err(error) => return Err(error),
    };

    Ok(bytes.with_headers([
        ("content-type", content_type),
        ("content-security-policy", logos::LOGO_CSP),
        ("x-content-type-options", "nosniff"),
        ("cache-control", logos::LOGO_CACHE_CONTROL),
    ]))
}
