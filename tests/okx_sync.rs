//! Testes da integração OKX API v5 (somente leitura) usando HTTP fakes do framework (sem internet).

use std::sync::atomic::{AtomicUsize, Ordering};

use app::config::services::{Okx, OkxCredentials};
use app::jobs::SyncOkx;
use app::models::{
    Account, Asset, Institution, JobRun, JobStatus, Origin, PositionDaily, RealizedGain, Transaction, TransactionKind,
};
use app::services::okx::client::{MAX_PAGES, OkxReadOnlyClient, validate_base_url};
use app::services::okx::fx::FixedPtaxProvider;
use app::services::okx::signing::{format_timestamp, sign_get};
use app::services::okx::sync::{self, OkxSyncError};
use app::services::okx::types::OkxError;
use app::testing::via_proxy;
use laravel::http::{Method, client};
use laravel::queue;
use laravel::testing::prelude::*;
use rust_decimal_macros::dec;

const TEST_API_KEY: &str = "test-okx-key-9911";
const TEST_SECRET_KEY: &str = "test-okx-secret-8822";
const TEST_PASSPHRASE: &str = "test-okx-passphrase-7733";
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

fn app_with_invalid_base_url() -> Application {
    app::testing::configure()
        .with_envs([
            ("OKX_API_KEY", TEST_API_KEY),
            ("OKX_SECRET_KEY", TEST_SECRET_KEY),
            ("OKX_PASSPHRASE", TEST_PASSPHRASE),
            ("OKX_BASE_URL", "https://evil.example.com"),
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

#[laravel::test(app = app_with_invalid_base_url)]
async fn rejects_base_url_outside_allowlist_and_non_https(app: Application) {
    let http = client::fake().prevent_stray_requests();

    for allowed in ["https://www.okx.com", "https://aws.okx.com/", "https://okx.test"] {
        assert!(validate_base_url(allowed).is_ok(), "deveria aceitar {allowed}");
    }

    for invalid in [
        "http://www.okx.com",
        "http://okx.test",
        "https://evil.example.com",
        "https://www.okx.com.evil.example.com",
        "https://user:pass@www.okx.com",
        "https://www.okx.com:8443",
        "https://www.okx.com/api/v5",
        "https://www.okx.com?foo=bar",
        "not-a-url",
    ] {
        assert!(
            matches!(validate_base_url(invalid), Err(OkxError::InvalidBaseUrl(_))),
            "deveria recusar URL '{invalid}'"
        );
    }

    let err = sync::run(&okx_config(&app), None, "tester").await.unwrap_err();
    assert!(matches!(err, OkxSyncError::Okx(OkxError::InvalidBaseUrl(_))));
    http.assert_nothing_sent();

    // Job registra invalid_base_url e encerra limpo sem fazer requisições.
    app.job(SyncOkx::default()).await.assert_succeeded();
    http.assert_nothing_sent();

    let run = JobRun::query()
        .filter(JobRun::job.eq("sync_okx"))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.status, JobStatus::Failed);
    assert_eq!(run.stats["status"], "invalid_base_url");

    // GET ?live=true com base_url inválida retorna 422 sem chamar a rede.
    let live = via_proxy(app.get("/integrations/okx?live=true")).await;
    live.assert_status(422);
    http.assert_nothing_sent();
}

#[laravel::test(app = app_with_okx)]
async fn rejects_redirects_and_disconnects_cleanly(app: Application) {
    // 1. Redirecionamento 302 é recusado sem seguir Location (evita vazar OK-ACCESS-*).
    let redirect_http = client::fake()
        .with(
            "okx.test/api/v5/account/config",
            client::response()
                .status(302)
                .header("location", "https://evil.example.com/steal")
                .body("Found"),
        )
        .prevent_stray_requests();

    let err = sync::run(&okx_config(&app), None, "tester").await.unwrap_err();
    assert!(
        matches!(err, OkxSyncError::Okx(OkxError::Blocked { status: 302, .. })),
        "esperava recusa de redirect 302, veio: {err:?}"
    );
    assert!(!err.to_string().contains("evil.example.com"));
    redirect_http.assert_sent_count(1);
    drop(redirect_http);

    // 2. Desconexão / falha de rede: erro sanitizado e job registra http_error sem derrubar worker.
    let disconnected = client::fake()
        .with("okx.test/api/v5/account/config", client::failed_connection())
        .prevent_stray_requests();

    app.job(SyncOkx::default()).await.assert_succeeded();
    disconnected.assert_sent_count(1);

    let run = JobRun::query()
        .filter(JobRun::job.eq("sync_okx"))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.status, JobStatus::Failed);
    assert_eq!(run.stats["status"], "http_error");
}

#[laravel::test(app = app_with_okx)]
async fn never_leaks_secrets_or_control_chars_in_debug_errors_job_runs_or_http_json(app: Application) {
    let config = okx_config(&app);
    let credentials = config.credentials().unwrap();
    let client = OkxReadOnlyClient::from_config(&config).unwrap();

    for debug_repr in [format!("{config:?}"), format!("{credentials:?}"), format!("{client:?}")] {
        assert_no_secrets_or_controls(&debug_repr);
    }

    // Servidor malicioso ecoa segredos + caracteres de controle em `perm`.
    let malicious_perm = format!(
        "trade\r\n\x1b[31m{TEST_API_KEY} {TEST_SECRET_KEY} {TEST_PASSPHRASE}\x00 {}",
        "x".repeat(200)
    );
    let _http = client::fake()
        .with(
            "okx.test/api/v5/account/config",
            okx_ok(json!([{ "uid": "123456", "perm": malicious_perm }])),
        )
        .prevent_stray_requests();

    // Job grava erro e stats sanitizados e truncados.
    app.job(SyncOkx::default()).await.assert_succeeded();
    let run = JobRun::query()
        .filter(JobRun::job.eq("sync_okx"))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.status, JobStatus::Failed);
    let run_error = run.error.unwrap_or_default();
    let run_stats = run.stats.to_string();
    assert_no_secrets_or_controls(&run_error);
    assert_no_secrets_or_controls(&run_stats);
    assert!(run.stats["detail"]["perm"].as_str().unwrap().chars().count() <= 67);

    // Resposta HTTP 403 do endpoint `?live=true` também nunca vaza segredos nem controle.
    let live = via_proxy(app.get("/integrations/okx?live=true")).await;
    live.assert_forbidden();
    let live_json = live.json().to_string();
    assert_no_secrets_or_controls(&live_json);

    // Também verifica Debug de `VerifiedOkxClient` quando a chave é válida.
    drop(_http);
    let _ok = client::fake()
        .with(
            "okx.test/api/v5/account/config",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only" }])),
        )
        .prevent_stray_requests();
    let verified = OkxReadOnlyClient::new(
        TEST_BASE_URL,
        OkxCredentials {
            api_key: TEST_API_KEY.to_string(),
            secret_key: TEST_SECRET_KEY.to_string(),
            passphrase: TEST_PASSPHRASE.to_string(),
        },
    )
    .unwrap()
    .verify_read_only()
    .await
    .unwrap();
    assert_no_secrets_or_controls(&format!("{verified:?}"));
}

#[laravel::test(app = app_with_okx)]
async fn rejects_unsafe_or_ambiguous_account_config_without_reading_data(app: Application) {
    // Permissões não exatamente iguais a "read_only".
    for unsafe_perm in [
        "read_only,trade",
        "read_only,withdraw",
        "trade",
        "",
        " read_only ",
        "read_only,",
        "read_only,read_only",
    ] {
        let http = client::fake()
            .with(
                "okx.test/api/v5/account/config",
                okx_ok(json!([{ "uid": "123456", "perm": unsafe_perm }])),
            )
            .prevent_stray_requests();

        let err = sync::run(&okx_config(&app), None, "tester").await.unwrap_err();
        assert!(
            matches!(err, OkxSyncError::Okx(OkxError::UnsafeKeyPermissions(_))),
            "esperava UnsafeKeyPermissions para '{unsafe_perm}', veio: {err:?}"
        );
        http.assert_sent_count(1);
    }

    // Quantidade de itens em /account/config diferente de 1 (0 ou 2 registros).
    for invalid_data in [
        json!([]),
        json!([
            { "uid": "1", "perm": "read_only" },
            { "uid": "2", "perm": "read_only" }
        ]),
        json!([
            { "uid": "1", "perm": "read_only" },
            { "uid": "2", "perm": "trade" }
        ]),
    ] {
        let http = client::fake()
            .with("okx.test/api/v5/account/config", okx_ok(invalid_data))
            .prevent_stray_requests();

        let err = sync::run(&okx_config(&app), None, "tester").await.unwrap_err();
        assert!(
            matches!(err, OkxSyncError::Okx(OkxError::Decode(_))),
            "esperava Decode para quantidade != 1, veio: {err:?}"
        );
        http.assert_sent_count(1);
    }

    assert_eq!(Transaction::query().count().await.unwrap(), 0);
}

#[laravel::test(app = app_with_okx)]
async fn imports_fills_distinct_by_inst_id_with_fees_counterparties_and_transfers_idempotently(app: Application) {
    // 2026-12-01T10:00:00Z = 1796119200000; 15:00:00Z = 1796137200000; 16:00:00Z = 1796140800000;
    // 2026-12-02T12:00:00Z = 1796212800000
    let http = fake_full_okx_session(
        json!([
            // Mesmo `tradeId: "1001"` em dois instrumentos distintos (`BTC-USDT` e `ETH-USDT`) não colide!
            {
                "instType": "SPOT",
                "instId": "ETH-USDT",
                "tradeId": "1001",
                "billId": "bill-eth-1",
                "side": "buy",
                "fillPx": "3000",
                "fillSz": "1",
                "fee": "-3",
                "feeCcy": "USDT",
                "fillTime": "1796140800000",
                "ts": "1796140800100"
            },
            {
                "instType": "SPOT",
                "instId": "BTC-USDT",
                "tradeId": "1001",
                "billId": "bill-btc-1",
                "side": "buy",
                "fillPx": "90000",
                "fillSz": "0.05",
                "fee": "-0.00005",
                "feeCcy": "BTC",
                "fillTime": "1796137200000",
                "ts": "1796137200100"
            }
        ]),
        json!([
            { "depId": "dep-usdt", "ccy": "USDT", "amt": "10000", "state": "2", "ts": "1796119200000" },
            { "depId": "dep-brl", "ccy": "BRL", "amt": "5000", "state": "2", "ts": "1796119200000" },
            { "depId": "dep-pending", "ccy": "BRL", "amt": "1000", "state": "1", "ts": "1796119200000" }
        ]),
        json!([
            { "wdId": "wd-btc", "ccy": "BTC", "amt": "0.00995", "fee": "0.00005", "feeCcy": "BTC", "state": "2", "ts": "1796212800000" }
        ]),
        json!([
            { "billId": "bill-btc-1", "ccy": "BTC", "type": "2", "balChg": "0.05", "tradeId": "1001", "ts": "1796137200000" },
            { "billId": "bill-xfer-1", "ccy": "USDT", "type": "1", "balChg": "-4500", "ts": "1796137200000" },
            { "billId": "bill-earn-1", "ccy": "USDT", "type": "13", "balChg": "2.5", "ts": "1796212800000" }
        ]),
        json!([
            { "billId": "bill-earn-1", "ccy": "USDT", "type": "13", "balChg": "2.5", "ts": "1796212800000" }
        ]),
        // Saldo real OKX bate com: BTC = (0.05 - 0.00005) - (0.00995 + 0.00005) = 0.03995;
        // ETH = 1; USDT = 10000 - 4500 - 3003 + 2.5 = 2499.5; BRL = 5000.
        json!([{
            "details": [
                { "ccy": "BTC", "eq": "0.03995" },
                { "ccy": "ETH", "eq": "1" },
                { "ccy": "USDT", "eq": "2499.5" },
                { "ccy": "BRL", "eq": "5000" }
            ]
        }]),
        json!([]),
        json!([]),
    );

    let ptax = FixedPtaxProvider { rate: Some(dec!(5.50)) };
    let first = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    // 2 fills: BTC-USDT (2 pernas) + ETH-USDT (3 pernas: ETH + venda USDT + taxa USDT) = 5
    // + 2 depósitos concluídos + 1 saque BTC + 1 bill earn (bonus) = 9.
    assert_eq!(first.inserted, 9);
    assert_eq!(first.pending_conversion.len(), 0);
    assert_eq!(
        first.ignored, 3,
        "depósito pendente + bill de trade + transferência interna"
    );
    assert_eq!(
        first.reconciliation.divergences_count, 0,
        "todos os saldos devem bater: {:?}",
        first.reconciliation.currencies
    );
    assert!(http.sent().iter().all(|request| request.method() == Method::GET));

    let btc = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .unwrap();
    let eth = Asset::query()
        .filter(Asset::symbol.eq("ETH"))
        .first()
        .await
        .unwrap()
        .unwrap();
    let usdt = Asset::query()
        .filter(Asset::symbol.eq("USDT"))
        .first()
        .await
        .unwrap()
        .unwrap();

    // Compra BTC com taxa na base (0.00005 BTC): quantidade líquida = 0.04995 BTC, fees BRL = 0.
    let btc_buy = Transaction::query()
        .filter(Transaction::asset_id.eq(btc.id) & Transaction::kind.eq(TransactionKind::Buy))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(btc_buy.origin, Origin::ImportOkx);
    assert_eq!(btc_buy.currency, "BRL");
    assert_eq!(decimal_opt(&btc_buy.quantity), Some(dec!(0.04995)));
    assert_eq!(decimal(&btc_buy.fees), dec!(0));

    // Saque BTC (0.00995 + taxa de rede 0.00005 = 0.01 BTC): TransferOut refletido no ledger, fees BRL = 0.
    let btc_pos = latest_position(btc.id).await;
    assert_eq!(decimal(&btc_pos.quantity), dec!(0.03995));
    assert!(btc.ledger_error.is_none());

    // ETH importado sem colidir com BTC mesmo com `tradeId = "1001"`.
    let eth_pos = latest_position(eth.id).await;
    assert_eq!(decimal(&eth_pos.quantity), dec!(1));
    assert_eq!(decimal(&eth_pos.total_cost), dec!(16516.5)); // (3000 + 3) * 5.50

    // Rendimento Simple Earn em USDT é gravado como `bonus` (não `interest`).
    let usdt_bonus = Transaction::query()
        .filter(Transaction::asset_id.eq(usdt.id) & Transaction::kind.eq(TransactionKind::Bonus))
        .first()
        .await
        .unwrap()
        .expect("Simple Earn deve ser gravado como bonus");
    assert_eq!(decimal_opt(&usdt_bonus.quantity), Some(dec!(2.5)));
    assert_eq!(decimal_opt(&usdt_bonus.unit_price), Some(dec!(5.5)));

    // USDT: depósito 10000 - compra BTC 4500 - compra ETH (3000 + 3) + earn 2.5 = 2499.5.
    let usdt_pos = latest_position(usdt.id).await;
    assert_eq!(decimal(&usdt_pos.quantity), dec!(2499.5));

    // Segunda execução: 100% idempotente.
    let second = sync::run_with_ptax(&okx_config(&app), Some(first.account_id), "higor", &ptax)
        .await
        .unwrap();
    assert_eq!(second.inserted, 0);
    assert_eq!(second.updated, 0);
    assert_eq!(second.unchanged, 9);
    assert_eq!(Transaction::query().count().await.unwrap(), 9);
}

#[laravel::test(app = app_with_okx)]
async fn isolates_unconverted_operations_without_ptax_and_imports_once_ptax_arrives(app: Application) {
    let _http = fake_full_okx_session(
        json!([
            {
                "instType": "SPOT",
                "instId": "BTC-USDT",
                "tradeId": "tr-no-ptax",
                "billId": "bill-no-ptax",
                "side": "buy",
                "fillPx": "90000",
                "fillSz": "0.05",
                "fee": "0",
                "feeCcy": "USDT",
                "fillTime": "1796137200000",
                "ts": "1796137200000"
            },
            {
                "instType": "SPOT",
                "instId": "ETH-BTC",
                "tradeId": "tr-crypto-pair",
                "billId": "bill-crypto-pair",
                "side": "buy",
                "fillPx": "0.035",
                "fillSz": "1",
                "fee": "0",
                "feeCcy": "BTC",
                "fillTime": "1796140800000",
                "ts": "1796140800000"
            }
        ]),
        json!([
            { "depId": "dep-usdt-1", "ccy": "USDT", "amt": "5000", "state": "2", "ts": "1796119200000" }
        ]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
    );

    // Sem PTAX: nenhum lançamento em USD/cripto entra em `transactions`; todos vão para `pending_conversion`.
    let no_ptax = FixedPtaxProvider { rate: None };
    let first = sync::run_with_ptax(&okx_config(&app), None, "higor", &no_ptax)
        .await
        .unwrap();

    assert_eq!(first.inserted, 0);
    assert_eq!(first.pending_conversion.len(), 3);
    assert_eq!(Transaction::query().count().await.unwrap(), 0);

    // Assim que a PTAX fica disponível: BTC-USDT + depósito USDT entram em BRL; ETH-BTC continua pendente.
    let with_ptax = FixedPtaxProvider { rate: Some(dec!(5.50)) };
    let second = sync::run_with_ptax(&okx_config(&app), Some(first.account_id), "higor", &with_ptax)
        .await
        .unwrap();

    // 1 depósito USDT + 2 pernas do fill BTC-USDT = 3 transações todas em BRL.
    assert_eq!(second.inserted, 3);
    assert_eq!(second.pending_conversion.len(), 1);
    assert_eq!(second.pending_conversion[0].inst_id.as_deref(), Some("ETH-BTC"));

    let all_tx = Transaction::query().get().await.unwrap();
    assert!(all_tx.iter().all(|tx| tx.currency == "BRL"));
}

#[laravel::test(app = app_with_okx)]
async fn orders_fills_by_fill_time_for_same_day_buy_and_sell_and_reconciles_zero_position(app: Application) {
    // OKX devolve ordem reversa: venda às 16:00 UTC vem ANTES da compra às 13:00 UTC no mesmo dia!
    let _http = fake_full_okx_session(
        json!([
            {
                "instType": "SPOT",
                "instId": "BTC-BRL",
                "tradeId": "tr-sell-afternoon",
                "billId": "bill-sell-2",
                "side": "sell",
                "fillPx": "520000",
                "fillSz": "0.1",
                "fee": "0",
                "feeCcy": "BRL",
                "fillTime": "1796140800000",
                "ts": "1796140800500"
            },
            {
                "instType": "SPOT",
                "instId": "BTC-BRL",
                "tradeId": "tr-buy-morning",
                "billId": "bill-buy-1",
                "side": "buy",
                "fillPx": "500000",
                "fillSz": "0.1",
                "fee": "0",
                "feeCcy": "BRL",
                "fillTime": "1796130000000",
                "ts": "1796130000500"
            }
        ]),
        json!([
            { "depId": "dep-brl-morning", "ccy": "BRL", "amt": "50000", "state": "2", "ts": "1796126400000" }
        ]),
        json!([]),
        json!([]),
        json!([]),
        // Depois da compra por 50.000 e venda por 52.000, saldo na OKX é 0 BTC e 52.000 BRL.
        json!([{ "details": [{ "ccy": "BRL", "eq": "52000" }] }]),
        json!([]),
        json!([]),
    );

    let ptax = FixedPtaxProvider { rate: None };
    let report = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    let btc = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert!(
        btc.ledger_error.is_none(),
        "ordenação por fillTime deve evitar venda antes da compra"
    );

    // Lucro realizado = (0.1 * 520000) - (0.1 * 500000) = 2000 BRL.
    let gain = RealizedGain::query()
        .filter(RealizedGain::asset_id.eq(btc.id))
        .first()
        .await
        .unwrap()
        .expect("venda deve registrar lucro realizado");
    assert_eq!(decimal(&gain.result), dec!(2000));

    // Posição final de BTC zerada e caixa BRL = 52.000 → zero divergências na conciliação!
    assert_eq!(
        report.reconciliation.divergences_count, 0,
        "{:?}",
        report.reconciliation.currencies
    );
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
                "fillTime": "1796137200000",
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

    let ptax_v1 = FixedPtaxProvider { rate: Some(dec!(5.00)) };
    let first = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax_v1)
        .await
        .unwrap();
    assert_eq!(first.inserted, 3); // buy BTC + sell USDT + deposit BRL

    let btc = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .unwrap();
    let buy = Transaction::query()
        .filter(Transaction::asset_id.eq(btc.id) & Transaction::kind.eq(TransactionKind::Buy))
        .first()
        .await
        .unwrap()
        .unwrap();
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

    // Nova execução com PTAX revisada (5.50): preço travado permanece 510000; demais campos livres atualizam;
    // depósito apagado à mão não é recriado.
    let ptax_v2 = FixedPtaxProvider { rate: Some(dec!(5.50)) };
    let second = sync::run_with_ptax(&okx_config(&app), Some(first.account_id), "higor", &ptax_v2)
        .await
        .unwrap();

    assert_eq!(second.inserted, 0);
    assert_eq!(second.manual_conflict, 1);
    assert_eq!(second.skipped_deleted, 1);

    let reloaded_buy = Transaction::find(buy.id).await.unwrap().unwrap();
    assert_eq!(decimal_opt(&reloaded_buy.unit_price), Some(dec!(510000)));
    assert_eq!(decimal_opt(&reloaded_buy.fx_rate), Some(dec!(5.50)));
    assert_eq!(decimal_opt(&reloaded_buy.gross_amount), Some(dec!(24750)));

    let active_deposits = Transaction::query()
        .filter(Transaction::kind.eq(TransactionKind::Contribution) & Transaction::deleted_at.is_null())
        .count()
        .await
        .unwrap();
    assert_eq!(active_deposits, 0);
}

#[laravel::test(app = app_with_okx)]
async fn reconciliation_uses_consolidated_date_brl_cash_and_live_get_never_writes_to_db(app: Application) {
    // 1. GET ?live=true com banco vazio NÃO cria instituição, conta nem transação.
    let _live_http = fake_full_okx_session(
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([{ "details": [{ "ccy": "BTC", "eq": "0.05" }, { "ccy": "BRL", "eq": "1200" }] }]),
        json!([{ "ccy": "BTC", "bal": "0.02" }]),
        json!([{ "ccy": "BTC", "amt": "0.01" }]),
    );

    let live = via_proxy(app.get("/integrations/okx?live=true")).await;
    live.assert_ok();
    let live_body: serde_json::Value = live.json();
    assert!(live_body["reconciliation"]["account_id"].is_null());
    assert_eq!(live_body["reconciliation"]["divergences_count"], 2);
    assert_eq!(Institution::query().count().await.unwrap(), 0);
    assert_eq!(Account::query().count().await.unwrap(), 0);
    assert_eq!(Transaction::query().count().await.unwrap(), 0);
    drop(_live_http);

    // 2. Compra BTC no dia 1 e vende tudo no dia 2 → posição consolidada é 0, não a linha antiga do dia 1!
    let _http = fake_full_okx_session(
        json!([
            {
                "instType": "SPOT",
                "instId": "BTC-BRL",
                "tradeId": "tr-day2-sell",
                "billId": "bill-day2",
                "side": "sell",
                "fillPx": "500000",
                "fillSz": "0.1",
                "fee": "0",
                "feeCcy": "BRL",
                "fillTime": "1796212800000",
                "ts": "1796212800000"
            },
            {
                "instType": "SPOT",
                "instId": "BTC-BRL",
                "tradeId": "tr-day1-buy",
                "billId": "bill-day1",
                "side": "buy",
                "fillPx": "500000",
                "fillSz": "0.1",
                "fee": "0",
                "feeCcy": "BRL",
                "fillTime": "1796126400000",
                "ts": "1796126400000"
            }
        ]),
        json!([
            { "depId": "dep-brl-zero", "ccy": "BRL", "amt": "50000", "state": "2", "ts": "1796119200000" }
        ]),
        json!([]),
        json!([]),
        json!([]),
        // OKX tem 0 BTC (zerado) e 50500 BRL (+500 divergência de caixa BRL).
        json!([{ "details": [{ "ccy": "BRL", "eq": "50500" }] }]),
        json!([]),
        json!([]),
    );

    let ptax = FixedPtaxProvider { rate: None };
    let synced = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    // BTC zerado não pode aparecer como posição local antiga de 0.1!
    assert!(
        synced.reconciliation.currencies.iter().all(|c| c.currency != "BTC"),
        "BTC zerado não deve gerar divergência fantasma: {:?}",
        synced.reconciliation.currencies
    );
    // A diferença de caixa BRL vira um ajuste automático rastreável, e a conciliação final bate.
    assert_eq!(synced.aligned.len(), 1);
    assert_eq!(synced.aligned[0].currency, "BRL");
    assert_eq!(synced.aligned[0].computed_before, "50000");
    assert_eq!(synced.aligned[0].okx_total, "50500");
    let brl = synced
        .reconciliation
        .currencies
        .iter()
        .find(|item| item.currency == "BRL")
        .expect("BRL presente na conciliação");
    assert_eq!(brl.computed_quantity, "50500");
    assert!(brl.matches && brl.suggestion.is_none());
    let automatic = || async {
        Transaction::query()
            .filter(Transaction::kind.eq(TransactionKind::BalanceAdjustment))
            .get()
            .await
            .unwrap()
            .into_iter()
            .filter(|tx| {
                tx.notes
                    .as_deref()
                    .is_some_and(|notes| notes.starts_with("Ajuste automático"))
            })
            .collect::<Vec<_>>()
    };
    let adjustments = automatic().await;
    assert_eq!(adjustments.len(), 1);
    assert_eq!(decimal_opt(&adjustments[0].gross_amount), Some(dec!(500)));
    assert_eq!(adjustments[0].origin, Origin::ImportOkx);

    // Sync repetido com o mesmo saldo não duplica o ajuste.
    let again = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();
    assert!(again.aligned.is_empty());
    assert_eq!(automatic().await.len(), 1);
}

#[laravel::test(app = app_with_okx)]
async fn signals_warning_when_pagination_reaches_max_pages(app: Application) {
    let page_counter = AtomicUsize::new(0);
    let _http = client::fake()
        .with(
            "okx.test/api/v5/account/config*",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only" }])),
        )
        .with("okx.test/api/v5/trade/fills-history*", move |_req: &client::Request| {
            let page = page_counter.fetch_add(1, Ordering::SeqCst);
            let mut batch = Vec::with_capacity(100);
            for idx in 0..100 {
                let id = page * 100 + idx;
                batch.push(json!({
                    "instType": "SPOT",
                    "instId": "BTC-BRL",
                    "tradeId": format!("tr-{id}"),
                    "billId": format!("bill-{id}"),
                    "side": "buy",
                    "fillPx": "500000",
                    "fillSz": "0.0001",
                    "fee": "0",
                    "feeCcy": "BRL",
                    "fillTime": format!("{}", 1796200000000i64 - (id as i64) * 1000),
                    "ts": format!("{}", 1796200000000i64 - (id as i64) * 1000)
                }));
            }
            okx_ok(serde_json::Value::Array(batch))
        })
        .with("okx.test/api/v5/asset/deposit-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/withdrawal-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/bills-archive*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/bills*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/balance*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/balances*", okx_ok(json!([])))
        .with("okx.test/api/v5/finance/savings/balance*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/asset-valuation*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/positions*", okx_ok(json!([])))
        .prevent_stray_requests();

    let ptax = FixedPtaxProvider { rate: None };
    let report = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.contains("fills-history") && warning.contains(&MAX_PAGES.to_string())),
        "esperava aviso de truncamento de paginação, veio: {:?}",
        report.warnings
    );
}

#[laravel::test(app = app_with_okx)]
async fn signals_warning_when_full_page_has_missing_or_repeated_cursor(app: Application) {
    // 100 depósitos com o mesmo `ts`: página 2 repete o cursor `after` e deve marcar `truncated = true`.
    let repeated_ts_batch: Vec<serde_json::Value> = (0..100)
        .map(|idx| {
            json!({
                "depId": format!("dep-same-ts-{idx}"),
                "ccy": "BRL",
                "amt": "10",
                "state": "2",
                "ts": "1796119200000"
            })
        })
        .collect();
    // 100 saques com `ts` vazio no último item: cursor ausente em página cheia também marca `truncated = true`.
    let missing_cursor_batch: Vec<serde_json::Value> = (0..100)
        .map(|idx| {
            json!({
                "wdId": format!("wd-empty-ts-{idx}"),
                "ccy": "BRL",
                "amt": "10",
                "state": "1",
                "ts": ""
            })
        })
        .collect();

    let _http = fake_full_okx_session(
        json!([]),
        serde_json::Value::Array(repeated_ts_batch),
        serde_json::Value::Array(missing_cursor_batch),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
    );

    let ptax = FixedPtaxProvider { rate: None };
    let report = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.contains("deposit-history")),
        "esperava aviso para cursor repetido em deposit-history: {:?}",
        report.warnings
    );
    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.contains("withdrawal-history")),
        "esperava aviso para cursor ausente em withdrawal-history: {:?}",
        report.warnings
    );
}

#[laravel::test(app = app_with_okx)]
async fn handles_base_fee_on_sell_and_quote_fee_without_artificial_realized_gain(app: Application) {
    struct DatePtax;
    impl app::services::okx::fx::PtaxProvider for DatePtax {
        fn usd_brl_on<'a>(&'a self, date: laravel::time::civil::Date) -> app::services::okx::fx::PtaxFuture<'a> {
            let rate = if date == laravel::time::civil::date(2026, 12, 1) {
                Some(dec!(5.00))
            } else {
                Some(dec!(5.50))
            };
            Box::pin(async move { Ok(rate) })
        }
    }

    // Dia 1 (2026-12-01, PTAX 5.00): deposita 5000 USDT + 50050 BRL; compra 0.1001 BTC @ 500000 BRL.
    // Dia 2 (2026-12-02, PTAX 5.50):
    // - compra 1 ETH @ 3000 USDT com taxa -3 USDT (feeCcy = USDT):
    //   venda de USDT = 3000 @ 5.50 (ganho cambial real = 3000 * 0.50 = 1500; ZERO ganho/perda na taxa de 3 USDT)
    // - vende 0.1 BTC @ 520000 BRL com taxa -0.0001 BTC (feeCcy = BTC):
    //   saem 0.1001 BTC da posição pelo valor líquido 52000 BRL → lucro realizado = 52000 - 50050 = 1950 BRL.
    let _http = fake_full_okx_session(
        json!([
            {
                "instType": "SPOT",
                "instId": "ETH-USDT",
                "tradeId": "tr-eth-quote-fee",
                "billId": "bill-eth-quote-fee",
                "side": "buy",
                "fillPx": "3000",
                "fillSz": "1",
                "fee": "-3",
                "feeCcy": "USDT",
                "fillTime": "1796212800000",
                "ts": "1796212800000"
            },
            {
                "instType": "SPOT",
                "instId": "BTC-BRL",
                "tradeId": "tr-btc-sell-base-fee",
                "billId": "bill-btc-sell-base-fee",
                "side": "sell",
                "fillPx": "520000",
                "fillSz": "0.1",
                "fee": "-0.0001",
                "feeCcy": "BTC",
                "fillTime": "1796216400000",
                "ts": "1796216400000"
            },
            {
                "instType": "SPOT",
                "instId": "BTC-BRL",
                "tradeId": "tr-btc-buy-day1",
                "billId": "bill-btc-buy-day1",
                "side": "buy",
                "fillPx": "500000",
                "fillSz": "0.1001",
                "fee": "0",
                "feeCcy": "BRL",
                "fillTime": "1796126400000",
                "ts": "1796126400000"
            }
        ]),
        json!([
            { "depId": "dep-usdt-d1", "ccy": "USDT", "amt": "5000", "state": "2", "ts": "1796119200000" },
            { "depId": "dep-brl-d1", "ccy": "BRL", "amt": "50050", "state": "2", "ts": "1796119200000" }
        ]),
        json!([]),
        json!([]),
        json!([]),
        json!([{
            "details": [
                { "ccy": "ETH", "eq": "1" },
                { "ccy": "USDT", "eq": "1997" },
                { "ccy": "BRL", "eq": "52000" }
            ]
        }]),
        json!([]),
        json!([]),
    );

    let report = sync::run_with_ptax(&okx_config(&app), None, "higor", &DatePtax)
        .await
        .unwrap();
    assert_eq!(
        report.reconciliation.divergences_count, 0,
        "saldos BTC, ETH, USDT e BRL devem bater 100%: {:?}",
        report.reconciliation.currencies
    );

    let eth = Asset::query()
        .filter(Asset::symbol.eq("ETH"))
        .first()
        .await
        .unwrap()
        .unwrap();
    let usdt = Asset::query()
        .filter(Asset::symbol.eq("USDT"))
        .first()
        .await
        .unwrap()
        .unwrap();
    let btc = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .unwrap();

    // ETH incorpora a taxa de 3 USDT uma única vez em `fees` (16.50 BRL).
    let eth_pos = latest_position(eth.id).await;
    assert_eq!(decimal(&eth_pos.total_cost), dec!(16516.5));

    // USDT: saem 3003 (3000 via Sell + 3 via TransferOut), mas a venda realiza lucro só sobre os 3000 USDT.
    let usdt_pos = latest_position(usdt.id).await;
    assert_eq!(decimal(&usdt_pos.quantity), dec!(1997));
    let usdt_gain = RealizedGain::query()
        .filter(RealizedGain::asset_id.eq(usdt.id))
        .first()
        .await
        .unwrap()
        .expect("venda de USDT gera ganho cambial apenas sobre gross_quote");
    assert_eq!(decimal(&usdt_gain.quantity), dec!(3000));
    assert_eq!(decimal(&usdt_gain.net_proceeds), dec!(16500));
    assert_eq!(decimal(&usdt_gain.cost), dec!(15000));
    assert_eq!(decimal(&usdt_gain.result), dec!(1500));

    // BTC: venda com taxa na base consome 0.1001 BTC e apura lucro líquido de 1950 BRL.
    let btc_pos = latest_position(btc.id).await;
    assert_eq!(decimal(&btc_pos.quantity), dec!(0));
    let btc_gain = RealizedGain::query()
        .filter(RealizedGain::asset_id.eq(btc.id))
        .first()
        .await
        .unwrap()
        .expect("venda de BTC gera lucro realizado");
    assert_eq!(decimal(&btc_gain.quantity), dec!(0.1001));
    assert_eq!(decimal(&btc_gain.net_proceeds), dec!(52000));
    assert_eq!(decimal(&btc_gain.cost), dec!(50050));
    assert_eq!(decimal(&btc_gain.result), dec!(1950));
}

#[laravel::test(app = app_with_okx)]
async fn crypto_deposit_without_known_cost_stays_pending_without_diluting_avg_price(app: Application) {
    let _http = fake_full_okx_session(
        json!([
            {
                "instType": "SPOT",
                "instId": "BTC-BRL",
                "tradeId": "tr-btc-buy-only",
                "billId": "bill-btc-buy-only",
                "side": "buy",
                "fillPx": "500000",
                "fillSz": "0.1",
                "fee": "0",
                "feeCcy": "BRL",
                "fillTime": "1796126400000",
                "ts": "1796126400000"
            }
        ]),
        json!([
            { "depId": "dep-brl-1", "ccy": "BRL", "amt": "50000", "state": "2", "ts": "1796119200000" },
            { "depId": "dep-btc-external", "ccy": "BTC", "amt": "0.2", "state": "2", "ts": "1796212800000" }
        ]),
        json!([]),
        json!([]),
        json!([]),
        json!([{ "details": [{ "ccy": "BTC", "eq": "0.3" }] }]),
        json!([]),
        json!([]),
    );

    let ptax = FixedPtaxProvider { rate: None };
    let report = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    assert_eq!(report.pending_conversion.len(), 1);
    assert_eq!(report.pending_conversion[0].kind, "deposit");
    assert_eq!(report.pending_conversion[0].external_id, "dep-btc-external");
    assert_eq!(report.pending_conversion[0].currency, "BTC");
    assert!(report.pending_conversion[0].reason.contains("custo de aquisição"));

    // PM de BTC permanece intacto em 500.000 BRL (não foi diluído para 166.666,67).
    let btc = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert!(btc.ledger_error.is_none());
    let btc_pos = latest_position(btc.id).await;
    assert_eq!(decimal(&btc_pos.quantity), dec!(0.1));
    assert_eq!(decimal(&btc_pos.avg_price), dec!(500000));
    assert_eq!(decimal(&btc_pos.total_cost), dec!(50000));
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
    drop(_blocked);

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
    app.get("/integrations/okx").await.assert_unauthorized();

    let response = via_proxy(app.get("/integrations/okx")).await;
    response.assert_ok();
    let body: serde_json::Value = response.json();
    assert_eq!(body["configured"], true);

    let queue = queue::fake();
    via_proxy(app.post("/integrations/okx"))
        .json(json!({}))
        .await
        .assert_status(202);
    queue.assert_pushed::<SyncOkx>();
}

#[laravel::test(app = app_with_okx)]
async fn manual_okx_sync_requires_proxy_auth_and_throttles_repeat_requests(app: Application) {
    let path = "/integrations/okx/syncs";
    app.post(path).await.assert_unauthorized();
    let queue = queue::fake();
    via_proxy(app.post(path))
        .json(json!({}))
        .await
        .assert_redirect_to("/portfolio");
    via_proxy(app.post(path))
        .json(json!({}))
        .await
        .assert_invalid(&["sync"]);
    queue.assert_pushed_times::<SyncOkx>(1);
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
        .with("okx.test/api/v5/asset/bills-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/convert/history*", okx_ok(json!([])))
        .with("okx.test/api/v5/fiat/deposit-order-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/fiat/withdrawal-order-history*", okx_ok(json!([])))
        .with(
            "okx.test/api/v5/asset/asset-valuation*",
            okx_ok(json!([{ "totalBal": "7800.50", "ts": "1796223600000" }])),
        )
        .with("okx.test/api/v5/account/positions*", okx_ok(json!([])))
        .prevent_stray_requests()
}

async fn latest_position(asset_id: i64) -> PositionDaily {
    PositionDaily::query()
        .filter(PositionDaily::asset_id.eq(asset_id) & PositionDaily::account_id.is_null())
        .order_by(PositionDaily::on_date.desc())
        .first()
        .await
        .unwrap()
        .expect("posição diária recalculada")
}

fn assert_no_secrets_or_controls(text: &str) {
    for secret in [TEST_API_KEY, TEST_SECRET_KEY, TEST_PASSPHRASE] {
        assert!(!text.contains(secret), "segredo vazou em: {text}");
    }
    assert!(
        !text.chars().any(|ch| ch.is_control()),
        "caractere de controle não sanitizado em: {text:?}"
    );
}

fn decimal(value: &laravel::numeric::Decimal) -> rust_decimal::Decimal {
    value.to_string().parse::<rust_decimal::Decimal>().unwrap().normalize()
}

fn decimal_opt(value: &Option<laravel::numeric::Decimal>) -> Option<rust_decimal::Decimal> {
    value.as_ref().map(decimal)
}

#[laravel::test(app = app_with_okx)]
async fn okx_pay_purchases_pix_and_converts_enter_the_ledger_and_the_rest_is_aligned(app: Application) {
    let _http = client::fake()
        .with(
            "okx.test/api/v5/account/config*",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only", "acctLv": "2" }])),
        )
        .with(
            "okx.test/api/v5/trade/fills-history*",
            okx_ok(json!([{
                "instType": "SPOT", "instId": "BTC-BRL", "tradeId": "tr-pay-1", "billId": "bill-pay-1",
                "side": "buy", "fillPx": "500000", "fillSz": "0.001", "fee": "0", "feeCcy": "BRL",
                "fillTime": "1796126400000", "ts": "1796126400000"
            }])),
        )
        .with("okx.test/api/v5/asset/deposit-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/withdrawal-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/bills-archive*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/bills*", okx_ok(json!([])))
        // Conta funding: compra pelo OKX Pay com os dois lados (BRL saiu, BTC entrou) e uma sem par.
        .with(
            "okx.test/api/v5/asset/bills-history*",
            okx_ok(json!([
                { "billId": "fb-1", "ccy": "BRL", "balChg": "-100", "type": "200", "ts": "1796130000000" },
                { "billId": "fb-2", "ccy": "BTC", "balChg": "0.0002", "type": "200", "ts": "1796130000000" },
                { "billId": "fb-3", "ccy": "BTC", "balChg": "0.0005", "type": "117", "ts": "1796133600000" },
                { "billId": "fb-4", "ccy": "BTC", "balChg": "0.0001", "type": "131", "ts": "1796137200000" }
            ])),
        )
        .with(
            "okx.test/api/v5/asset/convert/history*",
            okx_ok(json!([{
                "tradeId": "cv-1", "instId": "USDT-BRL", "side": "buy", "fillPx": "5.5", "baseCcy": "USDT",
                "quoteCcy": "BRL", "fillBaseSz": "20", "fillQuoteSz": "110", "state": "fullyFilled",
                "ts": "1796140800000"
            }])),
        )
        .with(
            "okx.test/api/v5/fiat/deposit-order-history*",
            okx_ok(json!([
                { "ordId": "pix-1", "ccy": "BRL", "amt": "800", "fee": "0", "state": "completed",
                  "cTime": "1796122800000", "paymentMethod": "PIX" },
                { "ordId": "pix-2", "ccy": "BRL", "amt": "50", "fee": "0", "state": "failed",
                  "cTime": "1796122900000", "paymentMethod": "PIX" }
            ])),
        )
        .with("okx.test/api/v5/fiat/withdrawal-order-history*", okx_ok(json!([])))
        // Saldo real: 0,001 + 0,0002 + 0,0005 BTC; BRL 800 − 500 − 100 − 110 = 90; 20 USDT.
        .with(
            "okx.test/api/v5/account/balance*",
            okx_ok(json!([{ "details": [{ "ccy": "BTC", "eq": "0.0017" }, { "ccy": "BRL", "eq": "90" }] }])),
        )
        .with(
            "okx.test/api/v5/asset/balances*",
            okx_ok(json!([{ "ccy": "USDT", "bal": "20" }])),
        )
        .with("okx.test/api/v5/finance/savings/balance*", okx_ok(json!([])))
        .with(
            "okx.test/api/v5/asset/asset-valuation*",
            okx_ok(json!([{ "totalBal": "300", "ts": "1796223600000" }])),
        )
        .with("okx.test/api/v5/account/positions*", okx_ok(json!([])))
        .prevent_stray_requests();

    let ptax = FixedPtaxProvider { rate: Some(dec!(5.5)) };
    let first = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    // PIX (800), fill BTC (2 pernas), compra OKX Pay pareada (2 pernas) e conversão USDT (2 pernas).
    assert_eq!(first.inserted, 7, "{first:?}");
    assert!(
        first.warnings.iter().any(|w| w.contains("OKX Pay")),
        "{:?}",
        first.warnings
    );
    // Só o BTC sem par na API é alinhado; BRL e USDT já batem pelos lançamentos reais.
    assert_eq!(first.aligned.len(), 1, "{:?}", first.aligned);
    assert_eq!(first.aligned[0].currency, "BTC");
    assert_eq!(first.aligned[0].computed_before, "0.0012");
    assert_eq!(first.reconciliation.divergences_count, 0, "{:?}", first.reconciliation);

    let btc = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(decimal(&latest_position(btc.id).await.quantity), dec!(0.0017));
    let usdt = Asset::query()
        .filter(Asset::symbol.eq("USDT"))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(decimal(&latest_position(usdt.id).await.quantity), dec!(20));
    let adjustment = Transaction::query()
        .filter(Transaction::kind.eq(TransactionKind::PositionAdjustment))
        .first()
        .await
        .unwrap()
        .expect("ajuste de posição");
    assert_eq!(adjustment.origin, Origin::ImportOkx);
    assert_eq!(decimal_opt(&adjustment.quantity), Some(dec!(0.0017)));
    assert!(adjustment.notes.as_deref().unwrap().contains("Ajuste automático"));

    let again = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();
    assert_eq!((again.inserted, again.aligned.len()), (0, 0));
    assert_eq!(again.reconciliation.divergences_count, 0);
}

#[laravel::test(app = app_with_okx)]
async fn okx_sync_job_asks_for_crypto_quotes_right_after(app: Application) {
    let _http = fake_full_okx_session(
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
        json!([]),
    );
    let queue = queue::fake();
    app.job(SyncOkx::default()).await.assert_succeeded();
    queue.assert_pushed_times::<app::jobs::SyncCoinGeckoQuotes>(1);
}

#[laravel::test(app = app_with_okx)]
async fn funding_and_convert_copies_of_a_trading_fill_are_not_imported_twice(app: Application) {
    let _http = client::fake()
        .with(
            "okx.test/api/v5/account/config*",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only", "acctLv": "2" }])),
        )
        .with(
            "okx.test/api/v5/trade/fills-history*",
            okx_ok(json!([
                { "instType": "SPOT", "instId": "BTC-BRL", "tradeId": "tr-1", "billId": "b-1", "side": "buy",
                  "fillPx": "500000", "fillSz": "0.0001", "fee": "0", "feeCcy": "BRL",
                  "fillTime": "1796126400000", "ts": "1796126400000" },
                { "instType": "SPOT", "instId": "BTC-BRL", "tradeId": "tr-2", "billId": "b-2", "side": "buy",
                  "fillPx": "500000", "fillSz": "0.0001", "fee": "0", "feeCcy": "BRL",
                  "fillTime": "1796126401000", "ts": "1796126401000" }
            ])),
        )
        .with("okx.test/api/v5/asset/deposit-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/withdrawal-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/bills-archive*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/bills*", okx_ok(json!([])))
        // A mesma compra (duas parciais no trading) refletida na funding e no histórico de conversões.
        .with(
            "okx.test/api/v5/asset/bills-history*",
            okx_ok(json!([
                { "billId": "fb-1", "ccy": "BRL", "balChg": "-100", "type": "200", "ts": "1796126430000" },
                { "billId": "fb-2", "ccy": "BTC", "balChg": "0.0002", "type": "200", "ts": "1796126430000" }
            ])),
        )
        .with(
            "okx.test/api/v5/asset/convert/history*",
            okx_ok(json!([{
                "tradeId": "cv-1", "instId": "BTC-BRL", "side": "buy", "fillPx": "500000",
                "fillBaseSz": "0.0001", "fillQuoteSz": "50", "state": "fullyFilled", "ts": "1796126400500"
            }])),
        )
        .with(
            "okx.test/api/v5/fiat/deposit-order-history*",
            okx_ok(
                json!([{ "ordId": "pix-1", "ccy": "BRL", "amt": "100.548", "fee": "0", "state": "completed",
                            "cTime": "1796122800000" }]),
            ),
        )
        .with("okx.test/api/v5/fiat/withdrawal-order-history*", okx_ok(json!([])))
        .with(
            "okx.test/api/v5/account/balance*",
            okx_ok(json!([{ "details": [{ "ccy": "BTC", "eq": "0.0002" }, { "ccy": "BRL", "eq": "0.548" }] }])),
        )
        .with("okx.test/api/v5/asset/balances*", okx_ok(json!([])))
        .with("okx.test/api/v5/finance/savings/balance*", okx_ok(json!([])))
        .with(
            "okx.test/api/v5/asset/asset-valuation*",
            okx_ok(json!([{ "totalBal": "20", "ts": "1796223600000" }])),
        )
        .with("okx.test/api/v5/account/positions*", okx_ok(json!([])))
        .prevent_stray_requests();

    let ptax = FixedPtaxProvider { rate: Some(dec!(5.5)) };
    let report = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    // PIX + duas execuções com a contrapartida BRL de cada; nada da funding nem da conversão.
    assert_eq!(report.inserted, 5, "{report:?}");
    assert!(report.aligned.is_empty(), "{:?}", report.aligned);
    assert_eq!(
        report.reconciliation.divergences_count, 0,
        "{:?}",
        report.reconciliation
    );
    let buys = Transaction::query()
        .filter(Transaction::kind.eq(TransactionKind::Buy))
        .get()
        .await
        .unwrap();
    assert_eq!(buys.len(), 2);
}

fn okx_session_with_funding(funding_bills: serde_json::Value) -> client::HttpFake {
    client::fake()
        .with(
            "okx.test/api/v5/account/config*",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only", "acctLv": "2" }])),
        )
        .with("okx.test/api/v5/trade/fills-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/deposit-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/withdrawal-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/bills-archive*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/bills*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/bills-history*", okx_ok(funding_bills))
        .with("okx.test/api/v5/asset/convert/history*", okx_ok(json!([])))
        .with("okx.test/api/v5/fiat/deposit-order-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/fiat/withdrawal-order-history*", okx_ok(json!([])))
        .with(
            "okx.test/api/v5/account/balance*",
            okx_ok(json!([{ "details": [{ "ccy": "BTC", "eq": "0.0007" }] }])),
        )
        .with("okx.test/api/v5/asset/balances*", okx_ok(json!([])))
        .with("okx.test/api/v5/finance/savings/balance*", okx_ok(json!([])))
        .with(
            "okx.test/api/v5/asset/asset-valuation*",
            okx_ok(json!([{ "totalBal": "70", "ts": "1796223600000" }])),
        )
        .with("okx.test/api/v5/account/positions*", okx_ok(json!([])))
        .prevent_stray_requests()
}

#[laravel::test(app = app_with_okx)]
async fn history_that_arrives_after_the_automatic_adjustment_on_the_same_day_is_realigned(app: Application) {
    let ptax = FixedPtaxProvider { rate: Some(dec!(5.5)) };

    // 1ª sync: a API ainda não mostra a compra; o BTC entra pelo ajuste automático.
    let first_http = okx_session_with_funding(json!([]));
    let first = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();
    drop(first_http);
    assert_eq!(first.aligned.len(), 1, "{:?}", first.aligned);

    // 2ª sync: a mesma compra aparece na funding com data de hoje (gravada depois do ajuste).
    let earlier_today = (laravel::now().timestamp().as_millisecond() - 1_000).to_string();
    let _second_http = okx_session_with_funding(json!([
        { "billId": "fb-1", "ccy": "BTC", "balChg": "0.0007", "type": "200", "ts": earlier_today },
        { "billId": "fb-2", "ccy": "USDT", "balChg": "-35", "type": "200", "ts": earlier_today }
    ]));
    let second = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    let btc = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(decimal(&latest_position(btc.id).await.quantity), dec!(0.0007));
    assert!(
        second
            .reconciliation
            .currencies
            .iter()
            .find(|item| item.currency == "BTC")
            .is_some_and(|item| item.matches),
        "{:?}",
        second.reconciliation
    );
}

#[laravel::test(app = app_with_okx)]
async fn pix_withdrawal_listed_in_both_histories_is_imported_once(app: Application) {
    let _http = client::fake()
        .with(
            "okx.test/api/v5/account/config*",
            okx_ok(json!([{ "uid": "123456", "perm": "read_only", "acctLv": "2" }])),
        )
        .with("okx.test/api/v5/trade/fills-history*", okx_ok(json!([])))
        .with(
            "okx.test/api/v5/asset/deposit-history*",
            okx_ok(json!([{ "depId": "d-1", "ccy": "BRL", "amt": "300", "state": "2", "ts": "1796122800000" }])),
        )
        .with(
            "okx.test/api/v5/asset/withdrawal-history*",
            okx_ok(
                json!([{ "wdId": "w-1", "ccy": "BRL", "amt": "100", "fee": "0", "feeCcy": "BRL",
                            "state": "2", "ts": "1796130000000" }]),
            ),
        )
        .with("okx.test/api/v5/account/bills-archive*", okx_ok(json!([])))
        .with("okx.test/api/v5/account/bills*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/bills-history*", okx_ok(json!([])))
        .with("okx.test/api/v5/asset/convert/history*", okx_ok(json!([])))
        .with(
            "okx.test/api/v5/fiat/deposit-order-history*",
            okx_ok(
                json!([{ "ordId": "pix-in", "ccy": "BRL", "amt": "300", "fee": "0", "state": "completed",
                            "cTime": "1796122790000" }]),
            ),
        )
        .with(
            "okx.test/api/v5/fiat/withdrawal-order-history*",
            okx_ok(
                json!([{ "ordId": "pix-out", "ccy": "BRL", "amt": "100", "fee": "0", "state": "completed",
                            "cTime": "1796129990000" }]),
            ),
        )
        .with(
            "okx.test/api/v5/account/balance*",
            okx_ok(json!([{ "details": [{ "ccy": "BRL", "eq": "200" }] }])),
        )
        .with("okx.test/api/v5/asset/balances*", okx_ok(json!([])))
        .with("okx.test/api/v5/finance/savings/balance*", okx_ok(json!([])))
        .with(
            "okx.test/api/v5/asset/asset-valuation*",
            okx_ok(json!([{ "totalBal": "40", "ts": "1796223600000" }])),
        )
        .with("okx.test/api/v5/account/positions*", okx_ok(json!([])))
        .prevent_stray_requests();

    let ptax = FixedPtaxProvider { rate: Some(dec!(5.5)) };
    let report = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    assert_eq!(report.inserted, 2, "{report:?}");
    assert!(report.aligned.is_empty(), "{:?}", report.aligned);
    assert_eq!(
        report.reconciliation.divergences_count, 0,
        "{:?}",
        report.reconciliation
    );
}

#[laravel::test(app = app_with_okx)]
async fn okx_pay_balance_informed_by_hand_is_left_alone_by_the_okx_sync(app: Application) {
    let ptax = FixedPtaxProvider { rate: Some(dec!(5.5)) };
    let first_http = okx_session_with_funding(json!([]));
    let first = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();
    drop(first_http);
    let okx = Account::query()
        .filter(Account::id.eq(first.account_id))
        .first()
        .await
        .unwrap()
        .unwrap();

    let pay = laravel::model::create!(Account {
        institution_id: okx.institution_id,
        name: "OKX Pay",
        kind: app::models::AccountKind::Crypto
    })
    .await
    .unwrap();
    let queue = queue::fake();
    via_proxy(app.post(format!("/accounts/{}/holdings", pay.id)))
        .json(json!({ "symbol": "BTC", "quantity": "0.5" }))
        .await
        .assert_redirect();
    drop(queue);
    let btc = Asset::query()
        .filter(Asset::symbol.eq("BTC"))
        .first()
        .await
        .unwrap()
        .unwrap();
    app::services::ledger::recalculate(btc.id).await.unwrap();

    let _second_http = okx_session_with_funding(json!([]));
    let second = sync::run_with_ptax(&okx_config(&app), None, "higor", &ptax)
        .await
        .unwrap();

    // A OKX continua com 0,0007 (o OKX Pay não entra na conciliação dela) e nada é realinhado.
    assert_eq!(second.account_id, okx.id);
    assert_eq!((second.inserted, second.aligned.len()), (0, 0), "{second:?}");
    assert_eq!(
        second.reconciliation.divergences_count, 0,
        "{:?}",
        second.reconciliation
    );
    let pay_entries = Transaction::query()
        .filter(Transaction::account_id.eq(pay.id) & Transaction::deleted_at.is_null())
        .get()
        .await
        .unwrap();
    assert_eq!(pay_entries.len(), 1);
    assert_eq!(pay_entries[0].origin, Origin::Manual);
    // O "antes" é da própria conta OKX Pay, não o BTC que está na OKX.
    assert!(
        pay_entries[0]
            .notes
            .as_deref()
            .unwrap()
            .contains("antes 0, diferença +0.5")
    );

    let latest = latest_position(btc.id).await;
    assert_eq!(decimal(&latest.quantity), dec!(0.5007));
    for (account_id, expected) in [(okx.id, dec!(0.0007)), (pay.id, dec!(0.5))] {
        let position = PositionDaily::query()
            .filter(
                PositionDaily::asset_id.eq(btc.id)
                    & PositionDaily::account_id.eq(account_id)
                    & PositionDaily::on_date.eq(latest.on_date),
            )
            .first()
            .await
            .unwrap()
            .expect("posição da conta");
        assert_eq!(decimal(&position.quantity), expected);
    }
}
