use laravel::schedule::{self, Schedule};

use crate::jobs::SyncOkx;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    // 08:40 America/Sao_Paulo = 11:40 UTC (Brasil sem horário de verão).
    schedule
        .job(SyncOkx::default())
        .daily_at("11:40")
        .without_overlapping()
        .on_one_runner();
}
