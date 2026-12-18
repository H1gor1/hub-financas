use laravel::model::model;
use laravel::time::Timestamp;

/// Credencial de um cliente MCP (Claude Code, Cursor…). O token em claro só existe na resposta
/// que o cria; aqui fica o SHA-256 em hexadecimal, que nunca vai para a página.
#[model]
pub struct McpToken {
    pub id: i64,
    pub name: String,
    #[serde(skip)]
    pub token_hash: String,
    pub prefix: String,
    pub expires_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
