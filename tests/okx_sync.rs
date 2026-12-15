//! Testes da integração OKX API v5 (somente leitura) usando HTTP fakes do framework (sem internet).

use app::config::services::Okx;
use app::jobs::SyncOkx;
use app::models::{Asset, JobRun, JobStatus, Origin, PositionDaily, Transaction, TransactionKind};
use app::services::okx::client::OkxReadOnlyClient;
use app::services::okx::fx::FixedPtaxProvider;
use app::services::okx::reconcile::SuggestedAdjustment;
use app::services::okx::signing::{format_timestamp, sign_get};
use app::services::okx::sync::{self, OkxSyncError};
use app::services::okx::types::OkxError;
use app::testing::via_proxy;
use laravel::http::{Method, client};
use laravel::queue;
use laravel::testing::prelude::*;
use rust_decimal_macros::dec;

const TEST_API_KEY: &str = "test-okx-key";
const TEST_SECRET_KEY: &str = "test-okx-secret";
const TEST_PASSPHRASE: &str = "test-okx-passphrase";
const TEST_BASE_URL: &str = "https://okx.test";

fn app_with_okx() -> Application {
    app::testing::configure()
        .with_envs([
            ("OKX_API_KEY", TEST_API_KEY),
            ("OKX_SECRET_KEY", TEST_SECRET_KEY),
            ("OKX_PASSPHRASE", TEST_PASSPHRASE),
            ("OKX_BASE_URL", TEST_BASE_URL),
        ])
        .create()
}

fn app_without_okx() -> Application {
    app::testing::configure()
        .with_envs([
            ("OKX_API_KEY", ""),
            ("OKX_SECRET_KEY", ""),
            ("OKX_PASSPHRASE", ""),
            ("OKX_BASE_URL", TEST_BASE_URL),
        ])
        .create()
}

fn okx_config(app: &Application) -> Okx {
    app.config().section::<Okx>().clone()
}

fn okx_ok(data: serde_json::Value) -> serde_json::Value {
    json!({ "code": "0", "msg": "", "data": data })
}

#[laravel::test(app = app_with_okx)]
async fn signs_get_request_with_hmac_sha256_headers(app: Application) {
    app.freeze_time();
    let expected_ts = format_timestamp(laravel::now().timestamp());
    let expected_sign = sign_get(TEST_SECRET_KEY, &expected_ts, "/api/v5/account/config");

    let http = client::fake()
        .with(
            "okx.test/api/v5/account/config",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only", "acctLv": "2" }])),
        )
        .prevent_stray_requests();

    let client = OkxReadOnlyClient::from_config(&okx_config(&app)).unwrap();
    let verified = client.verify_read_only().await.unwrap();
    assert_eq!(verified.account_config().uid.as_deref(), Some("123456"));

    http.assert_sent_count(1);
    http.assert_sent(|request| {
        request.method() == Method::GET
            && request.url() == "https://okx.test/api/v5/account/config"
            && request.has_header("OK-ACCESS-KEY", TEST_API_KEY)
            && request.has_header("OK-ACCESS-PASSPHRASE", TEST_PASSPHRASE)
            && request.has_header("OK-ACCESS-TIMESTAMP", &expected_ts)
            && request.has_header("OK-ACCESS-SIGN", &expected_sign)
    });
}

#[laravel::test(app = app_with_okx)]
async fn rejects_api_key_with_trade_or_withdraw_permission_without_reading_data(app: Application) {
    for unsafe_perm in ["read_only,trade", "read_only,withdraw", "trade", ""] {
        let http = client::fake()
            .with(
                "okx.test/api/v5/account/config",
                okx_ok(json!([{ "uid": "123456", "perm": unsafe_perm }])),
            )
            .prevent_stray_requests();

        let err = sync::run(&okx_config(&app), None, "tester").await.unwrap_err();
        assert!(
            matches!(err, OkxSyncError::Okx(OkxError::UnsafeKeyPermissions(ref perm)) if perm == unsafe_perm),
            "esperava UnsafeKeyPermissions para '{unsafe_perm}', veio: {err:?}"
        );

        http.assert_sent_count(1);
        http.assert_not_sent(|request| {
            request.url().contains("/balance")
                || request.url().contains("/fills")
                || request.url().contains("/bills")
                || request.url().contains("/deposit")
                || request.url().contains("/withdrawal")
        });
    }

    // Via job agendado: registra falha legível em job_runs, não importa nada e encerra sem loop.
    let http = client::fake()
        .with(
            "okx.test/api/v5/account/config",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only,trade" }])),
        )
        .prevent_stray_requests();

    app.job(SyncOkx::default()).await.assert_succeeded();

    http.assert_sent_count(1);
    assert_eq!(Transaction::query().count().await.unwrap(), 0);

    let run = JobRun::query()
        .filter(JobRun::job.eq("sync_okx"))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .expect("job_runs deve registrar a tentativa recusada");
    assert_eq!(run.status, JobStatus::Failed);
    assert_eq!(run.stats["status"], "unsafe_permissions");
    assert!(
        run.error
            .as_deref()
            .is_some_and(|message| message.contains("read_only")),
        "erro deve explicar recusa por permissão: {:?}",
        run.error
    );
}

#[laravel::test(app = app_with_okx)]
async fn imports_history_idempotently_with_origin_import_okx_and_recalculates_btc_pm(app: Application) {
    let http = fake_full_okx_session(
        // 2026-12-01T15:00:00Z = 1796137200000 ms
        json!([
            {
                "instType": "SPOT",
                "instId": "BTC-USDT",
                "tradeId": "tr-1001",
                "billId": "bill-trade-1",
                "side": "buy",
                "fillPx": "90000",
                "fillSz": "0.05",
                "fee": "-0.9",
                "feeCcy": "USDT",
                "ts": "1796137200000"
            }
        ]),
        json!([
            { "depId": "dep-1", "ccy": "BRL", "amt": "5000", "state": "2", "ts": "1796050800000" },
            { "depId": "dep-pending", "ccy": "BRL", "amt": "1000", "state": "1", "ts": "1796050800000" }
        ]),
        json!([
            { "wdId": "wd-1", "ccy": "BRL", "amt": "500", "fee": "0", "state": "2", "ts": "1796223600000" }
        ]),
        json!([
            { "billId": "bill-trade-1", "ccy": "BTC", "type": "2", "balChg": "0.05", "tradeId": "tr-1001", "ts": "1796137200000" },
            { "billId": "bill-xfer-1", "ccy": "USDT", "type": "1", "balChg": "-4500", "ts": "1796137200000" },
            { "billId": "bill-earn-1", "ccy": "USDT", "type": "13", "balChg": "2.5", "ts": "1796223600000" }
        ]),
        json!([
            { "billId": "bill-earn-1", "ccy": "USDT", "type": "13", "balChg": "2.5", "ts": "1796223600000" }
        ]),
        json!([{ "details": [{ "ccy": "BTC", "eq": "0.05" }] }]),
        json!([]),
        json!([]),
    );

    let ptax = FixedPtaxProvider { rate: Some(dec!(5.50)) };
    let first = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    // 1 fill (BTC buy) + 1 deposit concluído (BRL) + 1 withdrawal concluído (BRL) + 1 bill earn (USDT) = 4.
    assert_eq!(first.inserted, 4);
    assert_eq!(first.updated, 0);
    assert_eq!(first.unchanged, 0);
    assert_eq!(
        first.ignored, 3,
        "depósito pendente + bill de trade + transferência interna"
    );
    assert_eq!(Transaction::query().count().await.unwrap(), 4);

    // Todas as chamadas HTTP são exclusivamente GET.
    assert!(http.sent().iter().all(|request| request.method() == Method::GET));

    let btc = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .expect("ativo BTC criado");
    assert_eq!(btc.origin, Origin::ImportOkx);

    let buy = Transaction::query()
        .filter(Transaction::asset_id.eq(btc.id) & Transaction::kind.eq(TransactionKind::Buy))
        .first()
        .await
        .unwrap()
        .expect("compra de BTC importada");
    assert_eq!(buy.origin, Origin::ImportOkx);
    assert_eq!(buy.currency, "BRL");
    assert_eq!(decimal_opt(&buy.fx_rate), Some(dec!(5.50)));
    assert_eq!(decimal_opt(&buy.unit_price), Some(dec!(495000)));
    assert_eq!(decimal_opt(&buy.gross_amount), Some(dec!(24750)));
    assert_eq!(decimal(&buy.fees), dec!(4.95));

    // RecalculatePositions já rodou (sync em testes) e calculou PM de BTC em BRL: (24750 + 4.95) / 0.05 = 495099.
    let pos = PositionDaily::query()
        .filter(PositionDaily::asset_id.eq(btc.id) & PositionDaily::account_id.is_null())
        .order_by(PositionDaily::on_date.desc())
        .first()
        .await
        .unwrap()
        .expect("posição diária recalculada");
    assert_eq!(decimal(&pos.quantity), dec!(0.05));
    assert_eq!(decimal(&pos.total_cost), dec!(24754.95));
    assert_eq!(decimal(&pos.avg_price), dec!(495099));

    // Segunda execução com os mesmos dados: 100% idempotente, zero duplicatas.
    let second = sync::run_with_ptax(&okx_config(&app), Some(first.account_id), "higor", &ptax)
        .await
        .unwrap();
    assert_eq!(second.inserted, 0);
    assert_eq!(second.updated, 0);
    assert_eq!(second.unchanged, 4);
    assert_eq!(Transaction::query().count().await.unwrap(), 4);
}

#[laravel::test(app = app_with_okx)]
async fn preserves_locked_fields_and_does_not_recreate_manually_deleted_transactions(app: Application) {
    let _http = fake_full_okx_session(
        json!([
            {
                "instType": "SPOT",
                "instId": "BTC-USDT",
                "tradeId": "tr-lock-1",
                "billId": "bill-lock-1",
                "side": "buy",
                "fillPx": "90000",
                "fillSz": "0.05",
                "fee": "0",
                "feeCcy": "USDT",
                "ts": "1796137200000"
            }
        ]),
        json!([
            { "depId": "dep-del-1", "ccy": "BRL", "amt": "1000", "state": "2", "ts": "1796050800000" }
        ]),
        json!([]),
        json!([]),
        json!([]),
        json!([{ "details": [{ "ccy": "BTC", "eq": "0.05" }] }]),
        json!([]),
        json!([]),
    );

    // 1ª importação sem PTAX: grava em USD com unit_price = 90000 e gross_amount = 4500.
    let no_ptax = FixedPtaxProvider { rate: None };
    let first = sync::run_with_ptax(&okx_config(&app), None, "higor", &no_ptax)
        .await
        .unwrap();
    assert_eq!(first.inserted, 2);

    let buy = Transaction::query()
        .filter(Transaction::kind.eq(TransactionKind::Buy))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(buy.currency, "USD");

    let deposit = Transaction::query()
        .filter(Transaction::kind.eq(TransactionKind::Contribution))
        .first()
        .await
        .unwrap()
        .unwrap();

    // Usuário edita `unit_price` à mão (trava em locked_fields) e apaga o depósito à mão.
    via_proxy(app.patch(format!("/transactions/{}", buy.id)))
        .json(json!({ "unit_price": "510000" }))
        .await
        .assert_redirect();
    via_proxy(app.delete(format!("/transactions/{}", deposit.id)))
        .await
        .assert_redirect();

    // 2ª importação agora COM PTAX 5.50: preço travado permanece 510000; demais campos livres atualizam;
    // lançamento excluído à mão não é recriado.
    let with_ptax = FixedPtaxProvider { rate: Some(dec!(5.50)) };
    let second = sync::run_with_ptax(&okx_config(&app), Some(first.account_id), "higor", &with_ptax)
        .await
        .unwrap();

    assert_eq!(second.inserted, 0);
    assert_eq!(second.manual_conflict, 1);
    assert_eq!(second.skipped_deleted, 1);

    let reloaded_buy = Transaction::find(buy.id).await.unwrap().unwrap();
    assert_eq!(
        decimal_opt(&reloaded_buy.unit_price),
        Some(dec!(510000)),
        "campo editado à mão deve permanecer travado"
    );
    assert_eq!(
        reloaded_buy.currency, "BRL",
        "campo livre deve receber atualização com PTAX"
    );
    assert_eq!(decimal_opt(&reloaded_buy.fx_rate), Some(dec!(5.50)));
    assert_eq!(decimal_opt(&reloaded_buy.gross_amount), Some(dec!(24750)));

    let active_deposits = Transaction::query()
        .filter(Transaction::kind.eq(TransactionKind::Contribution) & Transaction::deleted_at.is_null())
        .count()
        .await
        .unwrap();
    assert_eq!(active_deposits, 0, "lançamento apagado à mão não pode ser recriado");
}

#[laravel::test(app = app_with_okx)]
async fn reconciliation_reports_balance_difference_without_modifying_ledger(app: Application) {
    // 1. Popula 0.05 BTC no livro-razão via primeira importação.
    let _http = fake_full_okx_session(
        json!([
            {
                "instType": "SPOT",
                "instId": "BTC-USDT",
                "tradeId": "tr-rec-1",
                "billId": "bill-rec-1",
                "side": "buy",
                "fillPx": "90000",
                "fillSz": "0.05",
                "fee": "0",
                "feeCcy": "USDT",
                "ts": "1796137200000"
            }
        ]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([{ "details": [{ "ccy": "BTC", "eq": "0.05" }] }]),
        json!([{ "ccy": "BTC", "bal": "0.02" }, { "ccy": "USDT", "bal": "500" }]),
        json!([{ "ccy": "BTC", "amt": "0.01" }]),
    );

    let ptax = FixedPtaxProvider { rate: Some(dec!(5.50)) };
    let synced = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();
    let tx_count_before = Transaction::query().count().await.unwrap();
    assert_eq!(tx_count_before, 1);

    // 2. Conciliação somente leitura (trading 0.05 + funding 0.02 + earn 0.01 = 0.08 BTC vs 0.05 calculado).
    let report = sync::reconcile_only(&okx_config(&app), Some(synced.account_id), "higor")
        .await
        .unwrap();

    assert_eq!(report.total_valuation_usd.as_deref(), Some("7800.50"));
    assert_eq!(report.divergences_count, 2);

    let btc = report
        .currencies
        .iter()
        .find(|item| item.currency == "BTC")
        .expect("BTC presente no relatório");
    assert!(!btc.matches);
    assert_eq!(btc.okx.trading, "0.05");
    assert_eq!(btc.okx.funding, "0.02");
    assert_eq!(btc.okx.savings, "0.01");
    assert_eq!(btc.okx.total, "0.08");
    assert_eq!(btc.computed_quantity, "0.05");
    assert_eq!(btc.difference, "0.03");
    assert_eq!(
        btc.suggestion,
        Some(SuggestedAdjustment::PositionAdjustment {
            target_quantity: "0.08".to_string(),
            delta: "0.03".to_string(),
        })
    );

    let usdt = report
        .currencies
        .iter()
        .find(|item| item.currency == "USDT")
        .expect("USDT presente no relatório");
    assert!(!usdt.matches);
    assert_eq!(usdt.difference, "500");

    // Nunca altera o livro-razão!
    assert_eq!(Transaction::query().count().await.unwrap(), tx_count_before);
}

#[laravel::test(app = app_without_okx)]
async fn missing_okx_secrets_skips_scheduled_job_cleanly(app: Application) {
    let http = client::fake().prevent_stray_requests();

    app.job(SyncOkx::default()).await.assert_succeeded();

    http.assert_nothing_sent();
    assert_eq!(Transaction::query().count().await.unwrap(), 0);

    let run = JobRun::query()
        .filter(JobRun::job.eq("sync_okx"))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .expect("job_runs deve registrar execução não configurada");
    assert_eq!(run.status, JobStatus::Succeeded);
    assert!(run.error.is_none());
    assert_eq!(run.stats["status"], "not_configured");
    assert!(
        run.stats["message"]
            .as_str()
            .is_some_and(|message| message.contains("não configurado"))
    );
}

#[laravel::test(app = app_with_okx)]
async fn retries_on_okx_50011_rate_limit_and_logs_persistent_block_without_crashing(app: Application) {
    // Caso 1: OKX retorna 50011 uma vez e depois responde 200 com code "0" → sucesso após retry.
    let http = client::fake()
        .with(
            "okx.test/api/v5/account/config",
            client::sequence()
                .push(json!({ "code": "50011", "msg": "Requests too frequent", "data": [] }))
                .push(okx_ok(json!([{ "uid": "123456", "perm": "read_only" }]))),
        )
        .prevent_stray_requests();

    let client = OkxReadOnlyClient::from_config(&okx_config(&app)).unwrap();
    let verified = client.verify_read_only().await.unwrap();
    assert_eq!(verified.account_config().perm, "read_only");
    http.assert_sent_count(2);
    drop(http);

    // Caso 2: OKX bloqueia (IP fora da whitelist / 50110) → job registra falha em job_runs e segue.
    let _blocked = client::fake()
        .with(
            "okx.test/api/v5/account/config",
            client::response()
                .status(401)
                .json(json!({ "code": "50110", "msg": "Your IP is not in the whitelist", "data": [] })),
        )
        .prevent_stray_requests();

    app.job(SyncOkx::default()).await.assert_succeeded();

    let run = JobRun::query()
        .filter(JobRun::job.eq("sync_okx"))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.status, JobStatus::Failed);
    assert_eq!(run.stats["status"], "blocked");
    assert!(
        run.error
            .as_deref()
            .is_some_and(|message| message.contains("whitelist"))
    );
    // Caso 3: OKX retorna HTTP 429 persistente → job registra rate_limited em job_runs e segue.
    let rate_limited = client::fake()
        .with(
            "okx.test/api/v5/account/config",
            client::response()
                .status(429)
                .header("retry-after", "1")
                .body("Too Many Requests"),
        )
        .prevent_stray_requests();

    app.job(SyncOkx::default()).await.assert_succeeded();
    rate_limited.assert_sent_count(3);

    let run = JobRun::query()
        .filter(JobRun::job.eq("sync_okx"))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.status, JobStatus::Failed);
    assert_eq!(run.stats["status"], "rate_limited");
}

#[laravel::test(app = app_with_okx)]
async fn http_routes_require_proxy_auth_and_dispatch_sync_job(app: Application) {
    // Sem cabeçalhos do Authelia → 401.
    app.get("/integrations/okx").await.assert_unauthorized();

    // GET padrão (somente banco).
    let response = via_proxy(app.get("/integrations/okx")).await;
    response.assert_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["configured"], true);

    // GET ?live=true com chave insegura → 403 e sem chamar /balance.
    let http = client::fake()
        .with(
            "okx.test/api/v5/account/config",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only,trade" }])),
        )
        .prevent_stray_requests();
    let live = via_proxy(app.get("/integrations/okx?live=true")).await;
    live.assert_forbidden();
    let live_body: serde_json::Value = live.json();
    assert_eq!(live_body["status"], "unsafe_permissions");
    http.assert_sent_count(1);
    drop(http);

    // GET ?live=true com chave estritamente read_only → 200 com relatório de conciliação.
    let _live_ok = fake_full_okx_session(
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([{ "details": [{ "ccy": "BTC", "eq": "0.1" }] }]),
        json!([]),
        json!([]),
    );
    let live_ok = via_proxy(app.get("/integrations/okx?live=true")).await;
    live_ok.assert_ok();
    let live_ok_body: serde_json::Value = live_ok.json();
    assert_eq!(live_ok_body["reconciliation"]["divergences_count"], 1);
    assert_eq!(Transaction::query().count().await.unwrap(), 0);
    drop(_live_ok);

    // POST /integrations/okx enfileira SyncOkx.
    let queue = queue::fake();
    via_proxy(app.post("/integrations/okx"))
        .json(json!({}))
        .await
        .assert_status(202);
    queue.assert_pushed::<SyncOkx>();
}

#[allow(clippy::too_many_arguments)]
fn fake_full_okx_session(
    fills: serde_json::Value,
    deposits: serde_json::Value,
    withdrawals: serde_json::Value,
    bills: serde_json::Value,
    bills_archive: serde_json::Value,
    trading: serde_json::Value,
    funding: serde_json::Value,
    savings: serde_json::Value,
) -> client::HttpFake {
    client::fake()
        .with(
            "okx.test/api/v5/account/config*",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only", "acctLv": "2" }])),
        )
        .with("okx.test/api/v5/trade/fills-history*", okx_ok(fills))
        .with("okx.test/api/v5/asset/deposit-history*", okx_ok(deposits))
        .with("okx.test/api/v5/asset/withdrawal-history*", okx_ok(withdrawals))
        .with("okx.test/api/v5/account/bills-archive*", okx_ok(bills_archive))
        .with("okx.test/api/v5/account/bills*", okx_ok(bills))
        .with("okx.test/api/v5/account/balance*", okx_ok(trading))
        .with("okx.test/api/v5/asset/balances*", okx_ok(funding))
        .with("okx.test/api/v5/finance/savings/balance*", okx_ok(savings))
        .with(
            "okx.test/api/v5/asset/asset-valuation*",
            okx_ok(json!([{ "totalBal": "7800.50", "ts": "1796223600000" }])),
        )
        .with("okx.test/api/v5/account/positions*", okx_ok(json!([])))
        .prevent_stray_requests()
}

fn decimal(value: &laravel::numeric::Decimal) -> rust_decimal::Decimal {
    value.to_string().parse::<rust_decimal::Decimal>().unwrap().normalize()
}

fn decimal_opt(value: &Option<laravel::numeric::Decimal>) -> Option<rust_decimal::Decimal> {
    value.as_ref().map(decimal)
}
