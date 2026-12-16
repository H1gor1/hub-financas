//! Testes de integração sintéticos da ligação Pluggy → movimentações bancárias/cartão
//! e do comando de conferência `statements:reconcile-pluggy`.

use app::models::{
    BankMovement, CreditCardStatement, ImportBatch, JobRun, JobStatus, MovementSource, MovementStatus, Origin,
    StatementBalanceCheck, Transaction,
};
use app::testing::via_proxy;
use laravel::http::client::{self, Attachment};
use laravel::testing::prelude::*;

const ITEM_ID: &str = "11112222-3333-4444-5555-666677778888";

fn configured() -> Application {
    app::testing::configure()
        .with_envs([
            ("APP_URL", "https://app.invalid"),
            ("PLUGGY_CLIENT_ID", "synthetic-client-id"),
            ("PLUGGY_CLIENT_SECRET", "synthetic-client-secret"),
        ])
        .create()
}

fn synthetic_checking_ofx() -> &'static str {
    r#"OFXHEADER:100
DATA:OFXSGML
VERSION:102
ENCODING:UTF-8
CHARSET:NONE
<OFX>
<SIGNONMSGSRSV1><SONRS><FI><ORG>NU PAGAMENTOS S.A.</ORG><FID>260</FID></FI></SONRS></SIGNONMSGSRSV1>
<BANKMSGSRSV1><STMTTRNRS><STMTRS><CURDEF>BRL</CURDEF>
<BANKACCTFROM><BANKID>0260</BANKID><ACCTID>888888-1</ACCTID><ACCTTYPE>CHECKING</ACCTTYPE></BANKACCTFROM>
<BANKTRANLIST><DTSTART>20260901</DTSTART><DTEND>20260930</DTEND>
<STMTTRN><TRNTYPE>CREDIT</TRNTYPE><DTPOSTED>20260905</DTPOSTED><TRNAMT>1500.00</TRNAMT><FITID>fitid-sal-01</FITID><MEMO>Transferência recebida pelo Pix - Empresa Exemplo</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260910</DTPOSTED><TRNAMT>-65.40</TRNAMT><FITID>fitid-pad-01</FITID><MEMO>Compra no débito - PADARIA AURORA LTDA</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260915</DTPOSTED><TRNAMT>-200.00</TRNAMT><FITID>fitid-fat-01</FITID><MEMO>Pagamento de fatura</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260920</DTPOSTED><TRNAMT>-30.00</TRNAMT><FITID>fitid-only-file</FITID><MEMO>Compra no débito - BANCA DE JORNAL</MEMO></STMTTRN>
</BANKTRANLIST>
<LEDGERBAL><BALAMT>1204.60</BALAMT><DTASOF>20260930</DTASOF></LEDGERBAL>
</STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>"#
}

fn synthetic_card_ofx() -> &'static str {
    r#"OFXHEADER:100
DATA:OFXSGML
VERSION:102
ENCODING:USASCII
CHARSET:1252
<OFX>
<SIGNONMSGSRSV1><SONRS><FI><ORG>NU PAGAMENTOS S.A.</ORG><FID>260</FID></FI></SONRS></SIGNONMSGSRSV1>
<CREDITCARDMSGSRSV1><CCSTMTTRNRS><CCSTMTRS><CURDEF>BRL</CURDEF>
<CCACCTFROM><ACCTID>card-acct-9999</ACCTID></CCACCTFROM>
<BANKTRANLIST><DTSTART>20260901</DTSTART><DTEND>20260928</DTEND>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260802</DTPOSTED><TRNAMT>-80.00</TRNAMT><FITID>fitid-parc</FITID><MEMO>Livraria Central - Parcela 2/6</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260912</DTPOSTED><TRNAMT>-50.00</TRNAMT><FITID>fitid-intl</FITID><MEMO>Cloud Service Intl</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260912</DTPOSTED><TRNAMT>-2.10</TRNAMT><FITID>fitid-intl</FITID><MEMO>IOF de "Cloud Service Intl"</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>CREDIT</TRNTYPE><DTPOSTED>20260914</DTPOSTED><TRNAMT>25.00</TRNAMT><FITID>fitid-est</FITID><MEMO>Crédito de "Loja Teste"</MEMO></STMTTRN>
</BANKTRANLIST>
<LEDGERBAL><BALAMT>-107.10</BALAMT><DTASOF>20260928</DTASOF></LEDGERBAL>
</CCSTMTRS></CCSTMTTRNRS></CREDITCARDMSGSRSV1></OFX>"#
}

async fn import_synthetic_files(app: &Application) {
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(
                synthetic_checking_ofx().as_bytes().to_vec(),
                "NU_888888_01SET2026_30SET2026.ofx",
            ),
        )
        .attach(
            "files[]",
            Attachment::from_data(synthetic_card_ofx().as_bytes().to_vec(), "Nubank_2026-10-08.ofx"),
        )
        .await
        .assert_redirect();

    let first = ImportBatch::query()
        .order_by(ImportBatch::id)
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", first.id)))
        .await
        .assert_redirect();
}

#[laravel::test(app = configured)]
async fn pluggy_sync_dedupes_against_file_imports_and_pairs_transfers(app: Application) {
    import_synthetic_files(&app).await;
    // 4 checking + 4 credit card vindos de arquivo
    assert_eq!(BankMovement::query().count().await.unwrap(), 8);

    let _http = client::fake()
        .with("api.pluggy.ai/auth", json!({ "apiKey": "fake-key" }))
        .with(
            &format!("api.pluggy.ai/items/{ITEM_ID}"),
            json!({
                "id": ITEM_ID,
                "status": "UPDATED",
                "connector": { "id": 201, "name": "Nubank" },
                "lastUpdatedAt": "2026-09-30T15:00:00Z"
            }),
        )
        .with(
            &format!("api.pluggy.ai/accounts?itemId={ITEM_ID}&pageSize=500&page=1"),
            json!({
                "page": 1,
                "totalPages": 1,
                "results": [
                    {
                        "id": "pluggy-acc-chk",
                        "itemId": ITEM_ID,
                        "type": "BANK",
                        "subtype": "CHECKING_ACCOUNT",
                        "name": "Conta Nu",
                        "number": "888888-1",
                        "currencyCode": "BRL",
                        "balance": 1154.60
                    },
                    {
                        "id": "pluggy-acc-cc",
                        "itemId": ITEM_ID,
                        "type": "CREDIT",
                        "subtype": "CREDIT_CARD",
                        "name": "Cartão Nu",
                        "number": "****9999",
                        "currencyCode": "BRL",
                        "balance": 27.10,
                        "creditData": { "creditLimit": 5000.00 }
                    }
                ]
            }),
        )
        .with(
            "api.pluggy.ai/bills?accountId=pluggy-acc-cc&pageSize=500&page=1",
            json!({
                "page": 1,
                "totalPages": 1,
                "results": [
                    {
                        "id": "pluggy-bill-oct",
                        "dueDate": "2026-10-08T12:00:00Z",
                        "totalAmount": 107.10,
                        "totalAmountCurrencyCode": "BRL"
                    }
                ]
            }),
        )
        .with(
            "api.pluggy.ai/v2/transactions?accountId=pluggy-acc-chk",
            json!({
                "next": null,
                "results": [
                    {
                        // Casa por providerId == FITID do arquivo -> NÃO duplica
                        "id": "pg-tx-sal",
                        "accountId": "pluggy-acc-chk",
                        "providerId": "fitid-sal-01",
                        "date": "2026-09-05T14:00:00Z",
                        "description": "Pix recebido Empresa Exemplo",
                        "currencyCode": "BRL",
                        "amount": 1500.00,
                        "type": "CREDIT",
                        "status": "POSTED"
                    },
                    {
                        // Casa por data (+1 dia) + valor + descrição normalizada -> NÃO duplica
                        "id": "pg-tx-pad",
                        "accountId": "pluggy-acc-chk",
                        "date": "2026-09-11T12:00:00Z",
                        "description": "PADARIA AURORA",
                        "currencyCode": "BRL",
                        "amount": -65.40,
                        "type": "DEBIT",
                        "status": "POSTED"
                    },
                    {
                        // Novo lançamento exclusivo do Pluggy
                        "id": "pg-tx-new-chk",
                        "accountId": "pluggy-acc-chk",
                        "date": "2026-09-25T15:00:00Z",
                        "description": "Supermercado Horizonte",
                        "currencyCode": "BRL",
                        "amount": -50.00,
                        "type": "DEBIT",
                        "status": "POSTED"
                    }
                ]
            }),
        )
        .with(
            "api.pluggy.ai/v2/transactions?accountId=pluggy-acc-cc",
            json!({
                "next": null,
                "results": [
                    {
                        // Casa parcela 2/6 no ciclo 2026-10 mesmo com data diferente da compra original -> NÃO duplica
                        "id": "pg-tx-parc",
                        "accountId": "pluggy-acc-cc",
                        "date": "2026-09-02T15:00:00Z",
                        "description": "Livraria Central",
                        "currencyCode": "BRL",
                        "amount": 80.00,
                        "type": "DEBIT",
                        "status": "POSTED",
                        "creditCardMetadata": {
                            "installmentNumber": 2,
                            "totalInstallments": 6,
                            "billId": "pluggy-bill-oct"
                        }
                    },
                    {
                        // Novo pagamento recebido no cartão (negativo na Pluggy -> +200 no modelo; pareia com o -200 do arquivo!)
                        "id": "pg-tx-cc-pay",
                        "accountId": "pluggy-acc-cc",
                        "date": "2026-09-16T12:00:00Z",
                        "description": "Pagamento recebido",
                        "currencyCode": "BRL",
                        "amount": -200.00,
                        "type": "CREDIT",
                        "status": "POSTED",
                        "creditCardMetadata": { "billId": "pluggy-bill-oct" }
                    },
                    {
                        // Nova compra pendente no cartão (positiva na Pluggy -> -120 no modelo, status=pending)
                        "id": "pg-tx-cc-pend",
                        "accountId": "pluggy-acc-cc",
                        "date": "2026-09-29T18:00:00Z",
                        "description": "Farmacia Pendente",
                        "currencyCode": "BRL",
                        "amount": 120.00,
                        "type": "DEBIT",
                        "status": "PENDING",
                        "creditCardMetadata": { "billId": "pluggy-bill-oct" }
                    }
                ]
            }),
        )
        .prevent_stray_requests();

    // Cadastra item na tela Conexões e dispara botão "Atualizar" (POST /connections/syncs)
    via_proxy(app.post("/connections"))
        .json(json!({ "item_id": ITEM_ID }))
        .await
        .assert_redirect_to("/connections");

    via_proxy(app.post("/connections/syncs"))
        .json(json!({ "item_id": ITEM_ID }))
        .await
        .assert_redirect_to("/connections");

    // 8 vindos de arquivo + 3 novos do Pluggy (1 checking + 1 card payment + 1 card pending) = 11 (ZERO duplicados!)
    let all = BankMovement::query().get().await.unwrap();
    assert_eq!(all.len(), 11);
    assert_eq!(all.iter().filter(|m| m.source == MovementSource::File).count(), 8);
    assert_eq!(all.iter().filter(|m| m.source == MovementSource::Pluggy).count(), 3);
    assert_eq!(all.iter().filter(|m| m.origin == Origin::ImportPluggy).count(), 3);
    assert_eq!(all.iter().filter(|m| m.status == MovementStatus::Pending).count(), 1);

    // Pagamento de fatura de arquivo (-200) pareou com Pagamento recebido do Pluggy (+200)!
    let paired = all.iter().filter(|m| m.transfer_group_id.is_some()).count();
    assert_eq!(paired, 2);

    // Fatura vinculada ao bill_id Pluggy
    let stmt = CreditCardStatement::query()
        .filter(CreditCardStatement::cycle_month.eq("2026-10"))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stmt.external_id.as_deref(), Some("pluggy-bill-oct"));

    // JobRun registrado e entregue na tela Conexões
    let job = JobRun::query()
        .filter(JobRun::job.eq("sync_pluggy"))
        .order_by(JobRun::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.status, JobStatus::Succeeded);
    assert_eq!(job.stats["inserted"], 3);
    assert_eq!(job.stats["matched_existing"], 3);

    // Conferência de saldo gravada com source = pluggy
    let pluggy_checks = StatementBalanceCheck::query()
        .filter(StatementBalanceCheck::source.eq(MovementSource::Pluggy))
        .count()
        .await
        .unwrap();
    assert_eq!(pluggy_checks, 2);

    // Tela Conexões renderiza `last_sync_job`
    via_proxy(app.get("/connections"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Connections/Index")
        .has("last_sync_job");

    // Reexecutar sincronização é 100% idempotente
    let config = app.config().section::<app::config::services::Pluggy>();
    let second = app::services::pluggy::sync::run(config, Some(ITEM_ID), "test")
        .await
        .unwrap();
    assert_eq!(second.inserted, 0);
    assert_eq!(second.matched_existing, 3);
    assert_eq!(BankMovement::query().count().await.unwrap(), 11);

    // Ledger de investimentos intacto
    assert_eq!(Transaction::query().count().await.unwrap(), 0);
}

#[laravel::test]
async fn reconcile_pluggy_command_reports_all_divergence_types_from_synthetic_dump(app: Application) {
    import_synthetic_files(&app).await;

    let dump = json!([
        {
            "item_id": ITEM_ID,
            "investments": [],
            "accounts": [
                {
                    "account": {
                        "id": "pg-chk",
                        "itemId": ITEM_ID,
                        "type": "BANK",
                        "subtype": "CHECKING_ACCOUNT",
                        "name": "Nubank Conta",
                        "number": "888888-1",
                        "currencyCode": "BRL",
                        "balance": 1204.60
                    },
                    "bills": [],
                    "transactions": [
                        {
                            // Exato
                            "id": "t1",
                            "accountId": "pg-chk",
                            "providerId": "fitid-sal-01",
                            "date": "2026-09-05T12:00:00Z",
                            "description": "Pix recebido Empresa Exemplo",
                            "currencyCode": "BRL",
                            "amount": 1500.00,
                            "type": "CREDIT",
                            "status": "POSTED"
                        },
                        {
                            // Divergência de valor (-65.40 no arquivo vs -66.90 no Pluggy)
                            "id": "t2",
                            "accountId": "pg-chk",
                            "date": "2026-09-10T12:00:00Z",
                            "description": "PADARIA AURORA LTDA",
                            "currencyCode": "BRL",
                            "amount": -66.90,
                            "type": "DEBIT",
                            "status": "POSTED"
                        },
                        {
                            // Divergência de data (4 dias depois de 2026-09-15 -> 2026-09-19)
                            "id": "t3",
                            "accountId": "pg-chk",
                            "date": "2026-09-19T12:00:00Z",
                            "description": "Pagamento de fatura",
                            "currencyCode": "BRL",
                            "amount": -200.00,
                            "type": "DEBIT",
                            "status": "POSTED"
                        },
                        {
                            // Só no Pluggy (POSTED)
                            "id": "t4",
                            "accountId": "pg-chk",
                            "date": "2026-09-26T12:00:00Z",
                            "description": "Tarifa Exclusiva Pluggy",
                            "currencyCode": "BRL",
                            "amount": -12.00,
                            "type": "DEBIT",
                            "status": "POSTED"
                        },
                        {
                            // Pendente no Pluggy
                            "id": "t5",
                            "accountId": "pg-chk",
                            "date": "2026-09-30T15:00:00Z",
                            "description": "Pix Pendente",
                            "currencyCode": "BRL",
                            "amount": -40.00,
                            "type": "DEBIT",
                            "status": "PENDING"
                        }
                    ]
                },
                {
                    "account": {
                        "id": "pg-cc",
                        "itemId": ITEM_ID,
                        "type": "CREDIT",
                        "subtype": "CREDIT_CARD",
                        "name": "Nubank Cartao",
                        "number": "****9999",
                        "currencyCode": "BRL",
                        "balance": 107.10
                    },
                    "bills": [
                        {
                            "id": "bill-1",
                            "dueDate": "2026-10-08T12:00:00Z",
                            "totalAmount": 107.10,
                            "totalAmountCurrencyCode": "BRL"
                        }
                    ],
                    "transactions": [
                        {
                            // Parcela 2/6 conciliada
                            "id": "c1",
                            "accountId": "pg-cc",
                            "date": "2026-09-02T12:00:00Z",
                            "description": "Livraria Central",
                            "currencyCode": "BRL",
                            "amount": 80.00,
                            "type": "DEBIT",
                            "status": "POSTED",
                            "creditCardMetadata": { "installmentNumber": 2, "totalInstallments": 6, "billId": "bill-1" }
                        },
                        {
                            // Compra internacional + IOF
                            "id": "c2",
                            "accountId": "pg-cc",
                            "date": "2026-09-12T12:00:00Z",
                            "description": "Cloud Service Intl",
                            "currencyCode": "BRL",
                            "amount": 50.00,
                            "type": "DEBIT",
                            "status": "POSTED",
                            "creditCardMetadata": { "billId": "bill-1" }
                        },
                        {
                            "id": "c3",
                            "accountId": "pg-cc",
                            "date": "2026-09-12T12:00:00Z",
                            "description": "IOF Cloud Service Intl",
                            "currencyCode": "BRL",
                            "amount": 2.10,
                            "type": "DEBIT",
                            "status": "POSTED",
                            "creditCardMetadata": { "billId": "bill-1" }
                        },
                        {
                            // Estorno com sinal invertido de propósito (Pluggy positivo -> vira -25 vs +25 no arquivo)
                            "id": "c4",
                            "accountId": "pg-cc",
                            "date": "2026-09-14T12:00:00Z",
                            "description": "Credito de Loja Teste",
                            "currencyCode": "BRL",
                            "amount": 25.00,
                            "type": "DEBIT",
                            "status": "POSTED",
                            "creditCardMetadata": { "billId": "bill-1" }
                        }
                    ]
                }
            ]
        }
    ]);

    let dir = std::env::temp_dir().join(format!("patrimonio-reconcile-{}", laravel::str::uuid()));
    std::fs::create_dir_all(&dir).unwrap();
    let dump_path = dir.join("pluggy-synthetic.json");
    let report_path = dir.join("conferencia-pluggy.md");
    std::fs::write(&dump_path, serde_json::to_string_pretty(&dump).unwrap()).unwrap();

    app.command_args([
        "statements:reconcile-pluggy",
        dump_path.to_str().unwrap(),
        "--report",
        report_path.to_str().unwrap(),
    ])
    .await
    .assert_successful();

    let md = std::fs::read_to_string(&report_path).unwrap();
    assert!(md.contains("Conferência Extratos de Arquivo × Pluggy"));
    assert!(md.contains("Nubank — Conta corrente"));
    assert!(md.contains("Nubank — Cartão de crédito"));
    // Verifica que todas as categorias de divergência/recorte apareceram no relatório
    assert!(md.contains("| valor |"), "deve apontar divergência de valor: {md}");
    assert!(md.contains("| data |"), "deve apontar divergência de data: {md}");
    assert!(md.contains("| sinal |"), "deve apontar divergência de sinal: {md}");
    assert!(md.contains("Pendentes no Pluggy"), "deve listar pendentes");
    assert!(md.contains("BANCA DE JORNAL"), "deve listar lançamento só no arquivo");
    assert!(
        md.contains("Tarifa Exclusiva Pluggy"),
        "deve listar lançamento só no Pluggy"
    );
    assert!(md.contains("Parcelas"), "deve incluir recorte de parcelas");
    assert!(md.contains("IOF"), "deve incluir recorte de IOF");
    assert!(md.contains("Estornos"), "deve incluir recorte de estornos");
    assert!(md.contains("Faturas (Pluggy × Arquivo)"), "deve comparar faturas");

    let _ = std::fs::remove_dir_all(&dir);
}

#[laravel::test]
async fn file_imported_after_pluggy_dedupes_without_duplicates_and_persists_pluggy_tx_id(app: Application) {
    // Ordem inversa (Pluggy PRIMEIRO -> Arquivo DEPOIS): não pode duplicar!
    let snap: Vec<providers::pluggy::Snapshot> = serde_json::from_value(json!([
        {
            "item_id": ITEM_ID,
            "investments": [],
            "accounts": [
                {
                    "account": {
                        "id": "pg-chk-rev",
                        "itemId": ITEM_ID,
                        "type": "BANK",
                        "subtype": "CHECKING_ACCOUNT",
                        "name": "Nubank Conta",
                        "number": "888888-1",
                        "currencyCode": "BRL",
                        "balance": 1204.60
                    },
                    "bills": [],
                    "transactions": [
                        {
                            "id": "pg-tx-rev-1",
                            "accountId": "pg-chk-rev",
                            "providerId": "fitid-sal-01",
                            "date": "2026-09-05T14:00:00Z",
                            "description": "Pix recebido Empresa Exemplo",
                            "currencyCode": "BRL",
                            "amount": 1500.00,
                            "type": "CREDIT",
                            "status": "POSTED"
                        },
                        {
                            "id": "pg-tx-rev-2",
                            "accountId": "pg-chk-rev",
                            "date": "2026-09-10T14:00:00Z",
                            "description": "PADARIA AURORA LTDA",
                            "currencyCode": "BRL",
                            "amount": -65.40,
                            "type": "DEBIT",
                            "status": "POSTED"
                        },
                        {
                            "id": "pg-tx-rev-3",
                            "accountId": "pg-chk-rev",
                            "date": "2026-09-15T14:00:00Z",
                            "description": "Pagamento de fatura",
                            "currencyCode": "BRL",
                            "amount": -200.00,
                            "type": "DEBIT",
                            "status": "POSTED"
                        },
                        {
                            "id": "pg-tx-rev-4",
                            "accountId": "pg-chk-rev",
                            "date": "2026-09-20T14:00:00Z",
                            "description": "BANCA DE JORNAL",
                            "currencyCode": "BRL",
                            "amount": -30.00,
                            "type": "DEBIT",
                            "status": "POSTED"
                        }
                    ]
                }
            ]
        }
    ]))
    .unwrap();

    // 1. Sync Pluggy primeiro
    let first = app::services::pluggy::sync::run_from_snapshots(&snap, "test")
        .await
        .unwrap();
    assert_eq!(first.inserted, 4);
    assert_eq!(BankMovement::query().count().await.unwrap(), 4);

    // 2. Importa o arquivo OFX correspondente DEPOIS
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(
                synthetic_checking_ofx().as_bytes().to_vec(),
                "NU_888888_01SET2026_30SET2026.ofx",
            ),
        )
        .await
        .assert_redirect();
    let batch = ImportBatch::query()
        .order_by(ImportBatch::id)
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", batch.id)))
        .await
        .assert_redirect();

    // Ainda exatamente 4 lançamentos (ZERO duplicados!) e `pluggy_transaction_id` preservado
    let movs = BankMovement::query().get().await.unwrap();
    assert_eq!(movs.len(), 4);
    assert!(movs.iter().all(|m| m.pluggy_transaction_id.is_some()));
    assert!(movs.iter().any(|m| m.external_id.as_deref() == Some("fitid-sal-01")));

    // 3. Rodar Pluggy de novo continua idempotente (casa por `pluggy_transaction_id`)
    let second = app::services::pluggy::sync::run_from_snapshots(&snap, "test")
        .await
        .unwrap();
    assert_eq!(second.inserted, 0);
    assert_eq!(BankMovement::query().count().await.unwrap(), 4);
}

#[laravel::test]
async fn pluggy_reconnect_pending_upgrade_reserves_iof_nupay_and_unique_date_amount(app: Application) {
    // 1. Importa arquivo com casos reais: Inter "Debito Automatico Fatura", Nubank NuPay 1/3 (-35.82) e IOF (-2.06)
    let inter_ofx = r#"OFXHEADER:100
DATA:OFXSGML
<OFX><SIGNONMSGSRSV1><SONRS><FI><ORG>Banco Intermedium S/A</ORG><FID>077</FID></FI></SONRS></SIGNONMSGSRSV1>
<BANKMSGSRSV1><STMTTRNRS><STMTRS><CURDEF>BRL</CURDEF>
<BANKACCTFROM><BANKID>077</BANKID><ACCTID>445566-7</ACCTID></BANKACCTFROM>
<BANKTRANLIST><DTSTART>20260901</DTSTART><DTEND>20260930</DTEND>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260902</DTPOSTED><TRNAMT>-134.88</TRNAMT><FITID>inter-fat-1</FITID><MEMO>Pagamento efetuado: "Debito Automatico Fatura Cartao Inter"</MEMO></STMTTRN>
</BANKTRANLIST><LEDGERBAL><BALAMT>200.00</BALAMT><DTASOF>20260930</DTASOF></LEDGERBAL>
</STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>"#;

    let mp_csv = "INITIAL_BALANCE;CREDITS;DEBITS;FINAL_BALANCE\n0,00;1.001,55;-300,00;701,55\n\n\
RELEASE_DATE;TRANSACTION_TYPE;REFERENCE_ID;TRANSACTION_NET_AMOUNT;PARTIAL_BALANCE\n\
05-09-2026;Pix recebido Empresa Exemplo;20001;1.000,00;1.000,00\n\
06-09-2026;Dinheiro reservado Cofrinho Teste;20002;-300,00;700,00\n\
08-09-2026;Rendimentos ;20003;1,55;701,55\n";

    let nu_cc_ofx = r#"OFXHEADER:100
DATA:OFXSGML
<OFX><SIGNONMSGSRSV1><SONRS><FI><ORG>NU PAGAMENTOS S.A.</ORG><FID>260</FID></FI></SONRS></SIGNONMSGSRSV1>
<CREDITCARDMSGSRSV1><CCSTMTTRNRS><CCSTMTRS><CURDEF>BRL</CURDEF>
<CCACCTFROM><ACCTID>nu-cc-7777</ACCTID></CCACCTFROM>
<BANKTRANLIST><DTSTART>20260901</DTSTART><DTEND>20260930</DTEND>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260901</DTPOSTED><TRNAMT>-35.82</TRNAMT><FITID>nupay-1</FITID><MEMO>Farmacia Exemplo - NuPay - 1/3</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260910</DTPOSTED><TRNAMT>-2.06</TRNAMT><FITID>iof-1</FITID><MEMO>IOF de "Cloud Exemplo"</MEMO></STMTTRN>
</BANKTRANLIST><LEDGERBAL><BALAMT>-37.88</BALAMT><DTASOF>20260930</DTASOF></LEDGERBAL>
</CCSTMTRS></CCSTMTTRNRS></CREDITCARDMSGSRSV1></OFX>"#;

    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(inter_ofx.as_bytes().to_vec(), "inter.ofx"),
        )
        .attach(
            "files[]",
            Attachment::from_data(mp_csv.as_bytes().to_vec(), "account_statement-sep.csv"),
        )
        .attach(
            "files[]",
            Attachment::from_data(nu_cc_ofx.as_bytes().to_vec(), "Nubank_2026-10-08.ofx"),
        )
        .await
        .assert_redirect();
    let batch = ImportBatch::query()
        .order_by(ImportBatch::id)
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", batch.id)))
        .await
        .assert_redirect();

    // 2. Sync Pluggy com:
    //    - Inter "Pagamento Fatura" (descrição diferente, mesma data+valor exato + saldo inicial derivado)
    //    - MP com reservedBalances (Cofrinho Teste = 305.00), espelho +300 OUTROS vazado e 2 Rendimentos extras no mesmo timestamp
    //    - Nubank cartão com NuPay -35.83 (diff 0.01), IOF -2.07 (diff 0.01), 1 PENDING que vira POSTED com ID novo e 1 PENDING que expira
    let snap1: Vec<providers::pluggy::Snapshot> = serde_json::from_value(json!([
        {
            "item_id": "item-inter",
            "investments": [],
            "accounts": [{
                "account": {
                    "id": "pg-inter-v1", "itemId": "item-inter", "type": "BANK", "subtype": "CHECKING_ACCOUNT",
                    "name": "BANCO INTER", "number": "445566-7", "currencyCode": "BRL", "balance": 205.00
                },
                "bills": [],
                "transactions": [
                    {
                        "id": "pg-inter-fat", "accountId": "pg-inter-v1", "date": "2026-09-02T12:00:00Z",
                        "description": "Pagamento efetuado - Pagamento Fatura - Titular Exemplo",
                        "currencyCode": "BRL", "amount": -134.88, "type": "DEBIT", "status": "POSTED"
                    },
                    {
                        "id": "pg-inter-post", "accountId": "pg-inter-v1", "date": "2026-10-02T12:00:00Z",
                        "description": "Credito posterior", "currencyCode": "BRL", "amount": 5.00, "type": "CREDIT", "status": "POSTED"
                    }
                ]
            }]
        },
        {
            "item_id": "item-mp",
            "investments": [],
            "accounts": [{
                "account": {
                    "id": "pg-mp-v1", "itemId": "item-mp", "type": "BANK", "subtype": "CHECKING_ACCOUNT",
                    "name": "Mercado Pago", "number": "998877-1", "currencyCode": "BRL", "balance": 701.55,
                    "bankData": {
                        "closingBalance": 701.55,
                        "hasReservedBalance": true,
                        "reservedBalances": [
                            { "name": "Cofrinho Teste", "identification": "aaaa1111-bbbb-2222-cccc-333344445555", "availableAmounts": [{ "amount": 305.00, "currencyCode": "BRL" }] }
                        ]
                    }
                },
                "bills": [],
                "transactions": [
                    {
                        "id": "pg-mp-1", "accountId": "pg-mp-v1", "date": "2026-09-05T15:00:00Z",
                        "description": "Pix recebido Empresa Exemplo", "currencyCode": "BRL", "amount": 1000.00, "type": "CREDIT", "status": "POSTED"
                    },
                    {
                        "id": "pg-mp-2", "accountId": "pg-mp-v1", "date": "2026-09-06T17:22:32.862Z",
                        "description": "Dinheiro reservado Cofrinho Teste", "operationType": "TRANSFERENCIA_SALDO_RESERVADO",
                        "currencyCode": "BRL", "amount": -300.00, "type": "DEBIT", "status": "POSTED"
                    },
                    {
                        // Espelho vazado do cofrinho 197ms depois -> DEVE ser ignorado!
                        "id": "pg-mp-leak-mirror", "accountId": "pg-mp-v1", "date": "2026-09-06T17:22:33.059Z",
                        "description": "Dinheiro reservado", "operationType": "OUTROS",
                        "currencyCode": "BRL", "amount": 300.00, "type": "CREDIT", "status": "POSTED"
                    },
                    {
                        "id": "pg-mp-rend-chk", "accountId": "pg-mp-v1", "date": "2026-09-08T07:56:50.823Z",
                        "description": "Rendimentos", "operationType": "RESGATE_APLIC_FINANCEIRA",
                        "currencyCode": "BRL", "amount": 1.55, "type": "CREDIT", "status": "POSTED"
                    },
                    {
                        // Rendimento de cofrinho no mesmo milissegundo -> DEVE ser ignorado na conta corrente!
                        "id": "pg-mp-rend-box", "accountId": "pg-mp-v1", "date": "2026-09-08T07:56:50.823Z",
                        "description": "Rendimentos", "operationType": "RESGATE_APLIC_FINANCEIRA",
                        "currencyCode": "BRL", "amount": 2.88, "type": "CREDIT", "status": "POSTED"
                    }
                ]
            }]
        },
        {
            "item_id": "item-nu",
            "investments": [],
            "accounts": [{
                "account": {
                    "id": "pg-nu-cc-v1", "itemId": "item-nu", "type": "CREDIT", "subtype": "CREDIT_CARD",
                    "name": "Nubank Gold", "number": "****7777", "currencyCode": "BRL", "balance": 107.88
                },
                "bills": [{ "id": "bill-nu-oct", "dueDate": "2026-10-08T00:00:00Z", "totalAmount": 37.90, "totalAmountCurrencyCode": "BRL" }],
                "transactions": [
                    {
                        "id": "pg-nu-nupay", "accountId": "pg-nu-cc-v1", "date": "2026-09-05T12:00:00Z",
                        "description": "Farmacia Exemplo", "currencyCode": "BRL", "amount": 35.83, "type": "DEBIT", "status": "POSTED",
                        "creditCardMetadata": { "installmentNumber": 1, "totalInstallments": 3, "billId": "bill-nu-oct" }
                    },
                    {
                        "id": "pg-nu-iof", "accountId": "pg-nu-cc-v1", "date": "2026-09-10T12:00:00Z",
                        "description": "IOF de compra internacional", "currencyCode": "BRL", "amount": 2.07, "type": "DEBIT", "status": "POSTED",
                        "creditCardMetadata": { "billId": "bill-nu-oct" }
                    },
                    {
                        "id": "pg-nu-pend-upgrade", "accountId": "pg-nu-cc-v1", "date": "2026-10-02T12:00:00Z",
                        "description": "Restaurante Pendente", "currencyCode": "BRL", "amount": 50.00, "type": "DEBIT", "status": "PENDING"
                    },
                    {
                        "id": "pg-nu-pend-stale", "accountId": "pg-nu-cc-v1", "date": "2026-10-03T12:00:00Z",
                        "description": "Autorizacao Cancelada", "currencyCode": "BRL", "amount": 20.00, "type": "DEBIT", "status": "PENDING"
                    }
                ]
            }]
        }
    ]))
    .unwrap();

    let r1 = app::services::pluggy::sync::run_from_snapshots(&snap1, "test")
        .await
        .unwrap();
    assert_eq!(
        r1.matched_existing, 6,
        "todos os 6 lançamentos dos 3 arquivos devem casar sem duplicar"
    );
    assert_eq!(
        r1.skipped_reserve_leaks, 2,
        "espelho +300 e rendimento de cofrinho 2.88 descartados"
    );
    assert_eq!(r1.reserve_accounts_synced, 1, "cofrinho criado como subconta Savings");

    // Confere saldos derivados == Pluggy em todas as contas (incluindo o cofrinho!)
    let summaries = app::services::statements::query::account_summaries().await.unwrap();
    let inter_sum = summaries
        .iter()
        .find(|s| s.account_number.as_deref() == Some("445566-7"))
        .unwrap();
    assert_eq!(inter_sum.display_balance.normalized().to_string(), "205");
    let mp_sum = summaries
        .iter()
        .find(|s| s.account_name.contains("Mercado Pago — Conta"))
        .unwrap();
    assert_eq!(mp_sum.display_balance.normalized().to_string(), "701.55");
    let box_sum = summaries
        .iter()
        .find(|s| s.account_name.contains("Cofrinho Teste"))
        .unwrap();
    assert_eq!(box_sum.display_balance.normalized().to_string(), "305");
    let nu_cc_sum = summaries
        .iter()
        .find(|s| s.account_name.contains("Nubank — Cartão"))
        .unwrap();
    // Pendentes (-50 e -20) NÃO entram em `computed_balance` / `outflows`, mas entram em `pending_balance` e `display_balance` (-107.88)
    assert_eq!(nu_cc_sum.pending_count, 2);
    assert_eq!(nu_cc_sum.pending_balance.normalized().to_string(), "-70");
    assert_eq!(nu_cc_sum.display_balance.normalized().to_string(), "-107.88");

    // 3. Simula RECONEXÃO Pluggy (novo `pluggy_account_id` + novos IDs de transação) + PENDING -> POSTED com ID NOVO + stale PENDING sumindo!
    let snap2: Vec<providers::pluggy::Snapshot> = serde_json::from_value(json!([
        {
            "item_id": "item-inter-reconnected",
            "investments": [],
            "accounts": [{
                "account": {
                    "id": "pg-inter-v2-NEW", "itemId": "item-inter-reconnected", "type": "BANK", "subtype": "CHECKING_ACCOUNT",
                    "name": "BANCO INTER", "number": "445566-7", "currencyCode": "BRL", "balance": 205.00
                },
                "bills": [],
                "transactions": [
                    {
                        "id": "pg-inter-fat-NEWID", "accountId": "pg-inter-v2-NEW", "date": "2026-09-02T12:00:00Z",
                        "description": "Pagamento efetuado - Pagamento Fatura - Titular Exemplo",
                        "currencyCode": "BRL", "amount": -134.88, "type": "DEBIT", "status": "POSTED"
                    },
                    {
                        "id": "pg-inter-post-NEWID", "accountId": "pg-inter-v2-NEW", "date": "2026-10-02T12:00:00Z",
                        "description": "Credito posterior", "currencyCode": "BRL", "amount": 5.00, "type": "CREDIT", "status": "POSTED"
                    }
                ]
            }]
        },
        {
            "item_id": "item-nu",
            "investments": [],
            "accounts": [{
                "account": {
                    "id": "pg-nu-cc-v1", "itemId": "item-nu", "type": "CREDIT", "subtype": "CREDIT_CARD",
                    "name": "Nubank Gold", "number": "****7777", "currencyCode": "BRL", "balance": 87.88
                },
                "bills": [{ "id": "bill-nu-oct", "dueDate": "2026-10-08T00:00:00Z", "totalAmount": 37.90, "totalAmountCurrencyCode": "BRL" }],
                "transactions": [
                    {
                        "id": "pg-nu-nupay", "accountId": "pg-nu-cc-v1", "date": "2026-09-05T12:00:00Z",
                        "description": "Farmacia Exemplo", "currencyCode": "BRL", "amount": 35.83, "type": "DEBIT", "status": "POSTED",
                        "creditCardMetadata": { "installmentNumber": 1, "totalInstallments": 3, "billId": "bill-nu-oct" }
                    },
                    {
                        "id": "pg-nu-iof", "accountId": "pg-nu-cc-v1", "date": "2026-09-10T12:00:00Z",
                        "description": "IOF de compra internacional", "currencyCode": "BRL", "amount": 2.07, "type": "DEBIT", "status": "POSTED",
                        "creditCardMetadata": { "billId": "bill-nu-oct" }
                    },
                    {
                        // Virou POSTED com ID DIFERENTE -> deve promover a linha PENDING existente sem duplicar!
                        "id": "pg-nu-posted-NEWID", "accountId": "pg-nu-cc-v1", "date": "2026-10-03T12:00:00Z",
                        "description": "Restaurante Pendente", "currencyCode": "BRL", "amount": 50.00, "type": "DEBIT", "status": "POSTED"
                    }
                ]
            }]
        }
    ]))
    .unwrap();

    let r2 = app::services::pluggy::sync::run_from_snapshots(&snap2, "test")
        .await
        .unwrap();
    assert_eq!(
        r2.inserted, 0,
        "reconexão e promoção PENDING->POSTED não podem duplicar nada"
    );
    assert_eq!(
        r2.stale_pending_removed, 1,
        "autorização pendente cancelada deve ser removida"
    );

    // Conta Inter religada ao novo `pluggy_account_id` sem criar conta duplicada
    let inter_accs = app::models::Account::query()
        .filter(app::models::Account::account_number.eq("445566-7") & app::models::Account::deleted_at.is_null())
        .get()
        .await
        .unwrap();
    assert_eq!(inter_accs.len(), 1);
    assert_eq!(inter_accs[0].pluggy_account_id.as_deref(), Some("pg-inter-v2-NEW"));

    // Restaurante Pendente virou POSTED com 1 único registro e Autorizacao Cancelada foi soft-deletada
    let nu_cc_movs = BankMovement::query()
        .filter(BankMovement::account_id.eq(nu_cc_sum.account_id) & BankMovement::deleted_at.is_null())
        .get()
        .await
        .unwrap();
    let rest: Vec<_> = nu_cc_movs
        .iter()
        .filter(|m| m.description_normalized.contains("Restaurante Pendente"))
        .collect();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].status, MovementStatus::Posted);
    assert_eq!(rest[0].pluggy_transaction_id.as_deref(), Some("pg-nu-posted-NEWID"));
    assert!(
        !nu_cc_movs
            .iter()
            .any(|m| m.description_normalized.contains("Autorizacao Cancelada")),
        "pendente expirada não deve permanecer ativa"
    );

    // Reconciliação no período fecha com 0 divergências reais e saldos batendo
    let (totals, _md) = app::services::pluggy::reconcile::reconcile_snapshots(&snap1)
        .await
        .unwrap();
    assert_eq!(totals.only_in_file, 0);
    assert_eq!(totals.only_in_pluggy, 0);
    assert_eq!(totals.date_divergences, 0);
    assert_eq!(totals.amount_divergences, 0);
    assert_eq!(totals.sign_divergences, 0);
    assert_eq!(totals.out_of_period_after, 1);
    assert_eq!(totals.reserve_leaks, 2);
}

fn order_checking_ofx() -> &'static str {
    r#"OFXHEADER:100
DATA:OFXSGML
VERSION:102
ENCODING:UTF-8
CHARSET:NONE
<OFX>
<SIGNONMSGSRSV1><SONRS><FI><ORG>NU PAGAMENTOS S.A.</ORG><FID>260</FID></FI></SONRS></SIGNONMSGSRSV1>
<BANKMSGSRSV1><STMTTRNRS><STMTRS><CURDEF>BRL</CURDEF>
<BANKACCTFROM><BANKID>0260</BANKID><ACCTID>777777-1</ACCTID><ACCTTYPE>CHECKING</ACCTTYPE></BANKACCTFROM>
<BANKTRANLIST><DTSTART>20260901</DTSTART><DTEND>20260930</DTEND>
<STMTTRN><TRNTYPE>CREDIT</TRNTYPE><DTPOSTED>20260905</DTPOSTED><TRNAMT>1500.00</TRNAMT><FITID>ord-sal</FITID><MEMO>Transferência recebida pelo Pix - Empresa Exemplo</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260915</DTPOSTED><TRNAMT>-200.00</TRNAMT><FITID>ord-fat</FITID><MEMO>Pagamento de fatura</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>CREDIT</TRNTYPE><DTPOSTED>20260921</DTPOSTED><TRNAMT>0.91</TRNAMT><FITID>ord-rend</FITID><MEMO>Rendimentos</MEMO></STMTTRN>
</BANKTRANLIST>
<LEDGERBAL><BALAMT>1300.91</BALAMT><DTASOF>20260930</DTASOF></LEDGERBAL>
</STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>"#
}

fn order_snapshot() -> serde_json::Value {
    let tx = |id: &str, date: &str, desc: &str, amount: f64| {
        json!({
            "id": id, "accountId": "ord-chk", "date": date, "description": desc,
            "currencyCode": "BRL", "amount": amount, "status": "POSTED",
            "type": if amount < 0.0 { "DEBIT" } else { "CREDIT" }
        })
    };
    let card_tx = |id: &str, date: &str, desc: &str, amount: f64, meta: serde_json::Value, status: &str| {
        json!({
            "id": id, "accountId": "ord-cc", "date": date, "description": desc, "currencyCode": "BRL",
            "amount": amount, "status": status, "type": if amount < 0.0 { "CREDIT" } else { "DEBIT" },
            "creditCardMetadata": meta
        })
    };
    json!([{
        "item_id": ITEM_ID,
        "investments": [],
        "accounts": [
            {
                "account": {
                    "id": "ord-chk", "itemId": ITEM_ID, "type": "BANK", "subtype": "CHECKING_ACCOUNT",
                    "name": "Conta Nu", "number": "777777-1", "currencyCode": "BRL", "balance": 1400.00,
                    "bankData": {
                        "hasReservedBalance": true,
                        "reservedBalances": [{ "name": "Cofrinho", "availableAmounts": [{ "amount": 500.00 }] }]
                    }
                },
                "bills": [],
                "transactions": [
                    tx("p-tarifa", "2026-08-20T12:00:00Z", "Tarifa avulsa", -50.00),
                    tx("p-sal", "2026-09-05T12:00:00Z", "Transferência recebida pelo Pix|Empresa Exemplo", 1500.00),
                    tx("p-fat", "2026-09-15T12:00:00Z", "Pagamento efetuado", -200.00),
                    // Lote multi-rendimento: conta (0,91) + cofrinhos no mesmo instante, cofrinho primeiro.
                    tx("p-rend-a", "2026-09-21T10:00:00Z", "Rendimentos", 0.02),
                    tx("p-rend-b", "2026-09-21T10:00:00Z", "Rendimentos", 0.91),
                    tx("p-rend-c", "2026-09-21T10:00:00Z", "Rendimentos", 0.41)
                ]
            },
            {
                "account": {
                    "id": "ord-cc", "itemId": ITEM_ID, "type": "CREDIT", "subtype": "CREDIT_CARD",
                    "name": "Cartão Nu", "number": "****9999", "currencyCode": "BRL", "balance": 227.10
                },
                "bills": [{ "id": "ord-bill", "dueDate": "2026-10-08T12:00:00Z", "totalAmount": 107.10,
                            "totalAmountCurrencyCode": "BRL" }],
                "transactions": [
                    // Pluggy data a parcela num dia diferente do arquivo: o arquivo manda.
                    card_tx("c-parc", "2026-09-12T15:00:00Z", "Livraria Central", 80.00,
                        json!({ "installmentNumber": 2, "totalInstallments": 6, "billId": "ord-bill" }), "POSTED"),
                    card_tx("c-intl", "2026-09-12T12:00:00Z", "Cloud Service Intl", 50.00, json!({ "billId": "ord-bill" }), "POSTED"),
                    card_tx("c-iof", "2026-09-12T12:00:00Z", "IOF de \"Cloud Service Intl\"", 2.10, json!({ "billId": "ord-bill" }), "POSTED"),
                    card_tx("c-est", "2026-09-14T12:00:00Z", "Crédito de \"Loja Teste\"", -25.00, json!({ "billId": "ord-bill" }), "POSTED"),
                    card_tx("c-fut", "2026-11-02T12:00:00Z", "Livraria Central", 120.00,
                        json!({ "installmentNumber": 4, "totalInstallments": 6 }), "PENDING")
                ]
            }
        ]
    }])
}

async fn clear_statement_data() {
    laravel::db::query!("DELETE FROM import_batches WHERE kind = 'bank_statement'")
        .statement()
        .await
        .unwrap();
    laravel::db::query!("DELETE FROM statement_balance_checks")
        .statement()
        .await
        .unwrap();
    laravel::db::query!("DELETE FROM bank_movements")
        .statement()
        .await
        .unwrap();
    laravel::db::query!("DELETE FROM credit_card_statements")
        .statement()
        .await
        .unwrap();
}

/// Fotografia comparável das movimentações ativas: por conta, cada linha com data, valor, status e tipo.
async fn movements_snapshot() -> Vec<String> {
    let rows = laravel::db::query!(
        "SELECT a.name || '|' || m.posted_on || '|' || m.amount || '|' || m.status || '|' || m.kind AS line \
         FROM bank_movements m JOIN accounts a ON a.id = m.account_id \
         WHERE m.deleted_at IS NULL ORDER BY 1"
    )
    .select()
    .await
    .unwrap();
    rows.iter().map(|r| r.try_get::<String>("line").unwrap()).collect()
}

async fn run_order(app: &Application, dir: &std::path::Path, pluggy_first: bool) -> Vec<String> {
    let snapshots: Vec<providers::pluggy::Snapshot> = serde_json::from_value(order_snapshot()).unwrap();
    let chk = dir.join("NU_777777_01SET2026_30SET2026.ofx");
    let card = dir.join("Nubank_2026-10-08.ofx");
    std::fs::write(&chk, order_checking_ofx()).unwrap();
    std::fs::write(&card, synthetic_card_ofx()).unwrap();
    let import = || async {
        app.command_args(["statements:import", chk.to_str().unwrap(), card.to_str().unwrap()])
            .await
            .assert_successful();
    };

    clear_statement_data().await;
    if pluggy_first {
        app::services::pluggy::sync::run_from_snapshots(&snapshots, "test")
            .await
            .unwrap();
        import().await;
    } else {
        import().await;
    }
    app::services::pluggy::sync::run_from_snapshots(&snapshots, "test")
        .await
        .unwrap();

    let again = app::services::pluggy::sync::run_from_snapshots(&snapshots, "test")
        .await
        .unwrap();
    assert_eq!((again.inserted, again.updated), (0, 0), "segundo sync deve ser neutro");

    // A conferência reconhece o lado do arquivo pelo lote de importação, qualquer que seja a ordem.
    let (totals, _) = app::services::pluggy::reconcile::reconcile_snapshots(&snapshots)
        .await
        .unwrap();
    let mut lines = movements_snapshot().await;
    lines.push(format!(
        "conferencia|{}|{}|{}",
        totals.matched_exact, totals.only_in_file, totals.only_in_pluggy
    ));
    lines
}

#[laravel::test]
async fn pluggy_first_then_files_matches_files_first_exactly(app: Application) {
    let dir = std::env::temp_dir().join(format!("patrimonio-order-{}", laravel::str::uuid()));
    std::fs::create_dir_all(&dir).unwrap();

    let files_first = run_order(&app, &dir, false).await;
    let pluggy_first = run_order(&app, &dir, true).await;
    assert_eq!(files_first, pluggy_first);
    assert!(
        pluggy_first.last().unwrap().starts_with("conferencia|7|0|"),
        "{pluggy_first:?}"
    );

    // O rendimento da conta é o do arquivo; os do cofrinho não ficam na conta corrente.
    let yields: Vec<&String> = pluggy_first.iter().filter(|l| l.contains("|2026-09-21|")).collect();
    assert_eq!(yields.len(), 1, "{pluggy_first:?}");
    assert!(yields[0].contains("|0.91|"));
    // A parcela fica com a data do arquivo, não a da Pluggy.
    assert!(pluggy_first.iter().any(|l| l.contains("|2026-08-02|-80")));

    let _ = std::fs::remove_dir_all(&dir);
}

#[laravel::test]
async fn pluggy_only_keeps_every_batch_yield_and_file_import_drops_reserve_ones(app: Application) {
    let snapshots: Vec<providers::pluggy::Snapshot> = serde_json::from_value(order_snapshot()).unwrap();
    app::services::pluggy::sync::run_from_snapshots(&snapshots, "test")
        .await
        .unwrap();

    let batch = BankMovement::query()
        .filter(BankMovement::category.eq(app::services::pluggy::sync::RESERVE_YIELD_BATCH))
        .count()
        .await
        .unwrap();
    assert_eq!(batch, 3, "sem arquivo nada é descartado");

    let dir = std::env::temp_dir().join(format!("patrimonio-yield-{}", laravel::str::uuid()));
    std::fs::create_dir_all(&dir).unwrap();
    let chk = dir.join("NU_777777_01SET2026_30SET2026.ofx");
    std::fs::write(&chk, order_checking_ofx()).unwrap();
    app.command_args(["statements:import", chk.to_str().unwrap()])
        .await
        .assert_successful();

    let live_yields = BankMovement::query()
        .filter(BankMovement::description_original.eq("Rendimentos") & BankMovement::deleted_at.is_null())
        .get()
        .await
        .unwrap();
    assert_eq!(live_yields.len(), 1);
    assert_eq!(live_yields[0].source, MovementSource::File);
    assert_eq!(live_yields[0].pluggy_transaction_id.as_deref(), Some("p-rend-b"));

    let _ = std::fs::remove_dir_all(&dir);
}

/// Itens conectados pelo conector "Meu Pluggy": o banco vem do código COMPE ou do nome das contas.
fn meu_pluggy_snapshot() -> serde_json::Value {
    let account =
        |id: &str, item: &str, kind: &str, subtype: &str, name: &str, balance: f64, bank: serde_json::Value| {
            json!({
                "account": {
                    "id": id, "itemId": item, "type": kind, "subtype": subtype, "name": name,
                    "currencyCode": "BRL", "balance": balance, "bankData": bank
                },
                "bills": [], "transactions": []
            })
        };
    json!([
        {
            "item_id": "item-inter", "investments": [],
            "accounts": [
                account("inter-chk", "item-inter", "BANK", "CHECKING_ACCOUNT", "BANCO EXEMPLO", 205.50,
                    json!({ "transferNumber": "077/0001/0000001-1" })),
                account("inter-cc", "item-inter", "CREDIT", "CREDIT_CARD", "GOLD", 76.33, json!(null))
            ]
        },
        {
            "item_id": "item-nu",
            "investments": [{
                "id": "inv-rdb", "itemId": "item-nu", "name": "Caixinha", "type": "FIXED_INCOME",
                "subtype": "RDB", "currencyCode": "BRL", "balance": 1000.00
            }],
            "accounts": [
                account("nu-chk", "item-nu", "BANK", "CHECKING_ACCOUNT", "Nu Pagamentos S.A. - Instituição de Pagamento", 3.17,
                    json!({ "hasReservedBalance": true, "reservedBalances": [] })),
                account("nu-cc", "item-nu", "CREDIT", "CREDIT_CARD", "gold", 525.55, json!(null))
            ]
        },
        {
            "item_id": "item-mp", "investments": [],
            "accounts": [
                account("mp-chk", "item-mp", "BANK", "CHECKING_ACCOUNT", "Conta X", 473.50, json!({
                    "transferNumber": "323/0001/0000003-3",
                    "reservedBalances": [{ "name": "Viagem", "identification": "reserva-viagem-0001",
                                           "availableAmounts": [{ "amount": 1832.90 }] }]
                }))
            ]
        }
    ])
}

#[laravel::test]
async fn meu_pluggy_items_use_the_real_bank_and_readable_names(app: Application) {
    use app::models::{Account, AccountKind, Institution, InstitutionKind, PluggyItem};
    use laravel::model::create;

    let _ = &app;
    let inter = create!(Institution {
        name: "Inter",
        kind: InstitutionKind::Bank
    })
    .await
    .unwrap();
    let aggregator = create!(Institution {
        name: "MeuPluggy",
        kind: InstitutionKind::Bank,
        origin: Origin::ImportPluggy
    })
    .await
    .unwrap();
    // Conta criada por um sync antigo, com o nome cru da Pluggy, sob "MeuPluggy".
    let generated = create!(Account {
        institution_id: aggregator.id,
        name: "BANCO EXEMPLO",
        kind: AccountKind::Checking,
        pluggy_account_id: Some("inter-chk".to_string()),
        origin: Origin::ImportPluggy
    })
    .await
    .unwrap();
    // Conta renomeada à mão: fica como está.
    let edited = create!(Account {
        institution_id: aggregator.id,
        name: "Minha conta do MP",
        kind: AccountKind::Checking,
        pluggy_account_id: Some("mp-chk".to_string()),
        origin: Origin::ImportPluggy,
        manually_edited: true
    })
    .await
    .unwrap();
    for id in ["item-inter", "item-nu", "item-mp"] {
        create!(PluggyItem {
            item_id: id,
            institution: "MeuPluggy",
            status: "UPDATED"
        })
        .await
        .unwrap();
    }

    let snapshots: Vec<providers::pluggy::Snapshot> = serde_json::from_value(meu_pluggy_snapshot()).unwrap();
    app::services::pluggy::sync::run_from_snapshots(&snapshots, "test")
        .await
        .unwrap();

    let item = |id: &'static str| async move {
        PluggyItem::query()
            .filter(PluggyItem::item_id.eq(id))
            .first()
            .await
            .unwrap()
            .unwrap()
            .institution
    };
    assert_eq!(item("item-inter").await, "Inter");
    assert_eq!(item("item-nu").await, "Nubank");
    assert_eq!(item("item-mp").await, "Mercado Pago");

    let by_pluggy = |id: &'static str| async move {
        let account = Account::query()
            .filter(Account::pluggy_account_id.eq(id) & Account::deleted_at.is_null())
            .first()
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("conta {id}"));
        let institution = Institution::find_or_fail(account.institution_id).await.unwrap().name;
        (account, institution)
    };

    let (account, institution) = by_pluggy("inter-chk").await;
    assert_eq!(
        (account.id, account.name.as_str(), account.institution_id),
        (generated.id, "Conta Inter", inter.id)
    );
    assert_eq!(institution, "Inter");
    let (account, institution) = by_pluggy("inter-cc").await;
    assert_eq!((account.name.as_str(), institution.as_str()), ("Cartão Inter", "Inter"));
    let (account, institution) = by_pluggy("nu-cc").await;
    assert_eq!(
        (account.name.as_str(), institution.as_str()),
        ("Cartão Nubank", "Nubank")
    );
    let (account, _) = by_pluggy("nu-chk").await;
    assert_eq!(account.name, "Conta Nubank");

    let (account, institution) = by_pluggy("mp-chk").await;
    assert_eq!((account.id, account.name.as_str()), (edited.id, "Minha conta do MP"));
    assert_eq!(institution, "MeuPluggy", "conta editada à mão não muda de instituição");

    let names: Vec<String> = Account::query()
        .filter(Account::kind.eq(AccountKind::Savings) & Account::deleted_at.is_null())
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|account| account.name)
        .collect();
    assert!(names.contains(&"Caixinhas Nubank".to_string()), "{names:?}");
    assert!(names.contains(&"Cofrinho Viagem".to_string()), "{names:?}");
    assert_eq!(
        Institution::query()
            .filter(Institution::name.eq("MeuPluggy") & Institution::deleted_at.is_null())
            .count()
            .await
            .unwrap(),
        1,
        "nenhuma instituição \"MeuPluggy\" nova"
    );
}

#[laravel::test]
async fn sync_keeps_an_account_outside_the_net_worth(app: Application) {
    use app::models::{Account, PluggyItem};
    use laravel::model::create;

    for id in ["item-inter", "item-nu", "item-mp"] {
        create!(PluggyItem {
            item_id: id,
            institution: "MeuPluggy",
            status: "UPDATED"
        })
        .await
        .unwrap();
    }
    let snapshots: Vec<providers::pluggy::Snapshot> = serde_json::from_value(meu_pluggy_snapshot()).unwrap();
    let caixinhas = || async {
        Account::query()
            .filter(Account::name.eq("Caixinhas Nubank") & Account::deleted_at.is_null())
            .first()
            .await
            .unwrap()
            .expect("caixinhas sincronizadas")
    };

    app::services::pluggy::sync::run_from_snapshots(&snapshots, "test")
        .await
        .unwrap();
    let before = caixinhas().await;
    via_proxy(app.put(format!("/accounts/{}/net-worth", before.id)))
        .json(json!({ "excluded_from_net_worth": true }))
        .await
        .assert_redirect();

    app::services::pluggy::sync::run_from_snapshots(&snapshots, "test")
        .await
        .unwrap();
    let after = caixinhas().await;
    assert_eq!(after.id, before.id);
    assert!(
        after.excluded_from_net_worth,
        "a sincronização não pode devolver a conta ao patrimônio"
    );
    assert!(!after.manually_edited);
    assert_eq!(after.pluggy_account_id, before.pluggy_account_id);

    via_proxy(app.get("/"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("set_aside", "1000");
}
