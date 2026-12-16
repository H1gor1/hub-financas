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
