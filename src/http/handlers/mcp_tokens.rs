//! Tokens de acesso ao MCP (somente leitura) e as instruções para conectar os clientes.

use laravel::config::Section;
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str;
use laravel::time::SignedDuration;
use laravel::validation::Valid;
use sha2::{Digest, Sha256};

use crate::config::services::Mcp;
use crate::models::McpToken;

/// `pmcp_` + 43 letras e dígitos do gerador seguro do sistema (≈ 256 bits).
const RANDOM_CHARS: usize = 43;
/// Quanto do token fica visível na lista: `pmcp_` e mais 6 caracteres.
const PREFIX_CHARS: usize = 11;

#[laravel::input]
#[validate(anyone)]
pub struct NewToken {
    #[validate(required, max_length(80))]
    pub name: String,
    #[validate(min_value(1), max_value(365))]
    pub expires_in_days: Option<i64>,
}

pub async fn index(config: Section<Mcp>) -> laravel::Result<Page> {
    page(&config).await
}

/// Responde com a própria página (sem redirecionar) para que o token em claro vá só nesta
/// resposta: um flash de sessão o gravaria na tabela `sessions`.
pub async fn store(config: Section<Mcp>, Valid(form): Valid<NewToken>) -> laravel::Result<Page> {
    let token = format!("pmcp_{}", str::random(RANDOM_CHARS));
    let expires_at = match form.expires_in_days {
        Some(days) => Some(
            laravel::now()
                .timestamp()
                .checked_add(SignedDuration::from_hours(days * 24))?,
        ),
        None => None,
    };
    create!(McpToken {
        name: form.name.trim(),
        token_hash: hex::encode(Sha256::digest(&token)),
        prefix: &token[..PREFIX_CHARS],
        expires_at,
    })
    .await?;
    Ok(page(&config)
        .await?
        .flash("token", token)
        .with_header("cache-control", "no-store"))
}

pub async fn destroy(mut mcp_token: McpToken) -> laravel::Result<Redirect> {
    if mcp_token.revoked_at.is_none() {
        update!(mcp_token {
            revoked_at: laravel::now()
        })
        .await?;
    }
    Ok(Redirect::to("/integrations/mcp"))
}

async fn page(config: &Mcp) -> laravel::Result<Page> {
    let tokens = McpToken::query().order_by(McpToken::id.desc()).get().await?;
    Ok(inertia::render(
        "Mcp/Index",
        props! {
            tokens,
            url => config.url(),
        },
    ))
}
