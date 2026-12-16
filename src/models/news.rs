use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum NewsKind {
    /// Achada na busca pelo ticker/nome do ativo.
    Search,
    /// Mudança numa página de RI cadastrada pelo usuário.
    Source,
}

/// Página pública (RI, comunicados de FII) lida de tempos em tempos pelo Firecrawl.
#[model]
pub struct NewsSource {
    pub id: i64,
    pub asset_id: Option<i64>,
    pub label: String,
    pub url: String,
    #[default]
    pub min_interval_hours: i32,
    pub content_hash: Option<String>,
    pub last_checked_at: Option<Timestamp>,
    pub last_ok_at: Option<Timestamp>,
    pub last_error: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[model]
pub struct NewsItem {
    pub id: i64,
    pub asset_id: Option<i64>,
    pub news_source_id: Option<i64>,
    pub kind: NewsKind,
    pub title: String,
    pub url: String,
    pub summary: String,
    #[serde(skip)]
    pub markdown: Option<String>,
    pub published_at: Option<Timestamp>,
    #[default]
    pub fetched_at: Timestamp,
    pub content_hash: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}
