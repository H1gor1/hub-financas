mod pluggy_dump;
pub mod statements;

use laravel::schedule::{self, Schedule};

use crate::jobs::{
    SyncBrapiQuotes, SyncCoinGeckoLogos, SyncCoinGeckoQuotes, SyncNews, SyncOkx, SyncPluggy, SyncPtaxRates,
};

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    // O scheduler trabalha em UTC. As duas janelas cobrem UTC−3 e um eventual horário de verão.
    schedule
        .job(SyncBrapiQuotes { force: false })
        .cron("30 10,11 * * 1-5")
        .when(async || Ok(laravel::now().in_tz("America/Sao_Paulo")?.hour() == 8))
        .on_one_runner();
    // Cripto negocia o dia todo: de hora em hora (~720 chamadas/mês, dentro do plano Demo).
    schedule
        .job(SyncCoinGeckoQuotes)
        .cron("35 * * * *")
        .without_overlapping()
        .on_one_runner();
    schedule
        .job(SyncCoinGeckoLogos)
        .cron("45 10,11 * * *")
        .when(async || Ok(laravel::now().in_tz("America/Sao_Paulo")?.hour() == 8))
        .on_one_runner();
    schedule
        .job(SyncPtaxRates)
        .cron("45 15,16 * * 1-5")
        .when(async || Ok(laravel::now().in_tz("America/Sao_Paulo")?.hour() == 13))
        .on_one_runner();
    // 08:40 America/Sao_Paulo = 11:40 UTC (Brasil sem horário de verão).
    schedule
        .job(SyncOkx::default())
        .daily_at("11:40")
        .without_overlapping()
        .on_one_runner();
    // 08:45 America/Sao_Paulo = 11:45 UTC: sincroniza itens Pluggy cadastrados.
    schedule
        .job(SyncPluggy::default())
        .daily_at("11:45")
        .without_overlapping()
        .on_one_runner();
    // Notícias às 07:00 e às 18:00 de São Paulo (10:00 e 21:00 UTC): poucas buscas por dia.
    schedule
        .job(SyncNews)
        .cron("0 10,21 * * *")
        .without_overlapping()
        .on_one_runner();
}
