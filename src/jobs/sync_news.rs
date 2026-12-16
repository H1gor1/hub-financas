use laravel::queue::{Queueable, job};

use crate::services::news;

/// Notícias e páginas de RI via Firecrawl. Uma tentativa só: notebook desligado não é motivo
/// para insistir, a próxima rodada agendada (ou o botão) tenta de novo.
#[derive(Queueable)]
pub struct SyncNews;

#[job(tries = 1, timeout = 45.minutes())]
impl SyncNews {
    async fn handle(self) -> laravel::Result<()> {
        news::sync().await
    }
}
