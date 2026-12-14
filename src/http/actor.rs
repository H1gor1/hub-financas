//! Quem está fazendo a requisição, para a auditoria.

use laravel::prelude::*;

/// Usuário autenticado pelo proxy e usado na auditoria.
#[derive(Clone, Debug)]
pub struct Actor(pub String);

impl Actor {
    pub fn from_request(request: &Request) -> Actor {
        request
            .extension::<Actor>()
            .cloned()
            .unwrap_or_else(|| Actor("local".to_string()))
    }
}
