//! Quem está fazendo a requisição, para a auditoria.

use laravel::prelude::*;

/// Nome do usuário autenticado. O middleware de proxy confiável (Authelia) o insere
/// nas extensões da requisição; sem ele (dev e testes) o ator é `local`.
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
