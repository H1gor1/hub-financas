//! Testes de integração de extratos bancários e faturas de cartão (HTTP, serviço e CLI).
//! Todos os dados abaixo são SINTÉTICOS (nenhum dado real).

use app::models::{
    Account, AccountKind, BankMovement, BankMovementKind, CreditCardStatement, ImportBatch, ImportKind, ImportStatus,
    MovementSource, StatementBalanceCheck, Transaction,
};
use app::testing::via_proxy;
use laravel::http::client::Attachment;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;

fn dec(s: &str) -> Decimal {
    s.parse::<Decimal>().unwrap().normalized()
}

fn nubank_checking_ofx() -> &'static str {
    r#"OFXHEADER:100
DATA:OFXSGML
VERSION:102
ENCODING:UTF-8
CHARSET:NONE
<OFX>
<SIGNONMSGSRSV1><SONRS><FI><ORG>NU PAGAMENTOS S.A.</ORG><FID>260</FID></FI></SONRS></SIGNONMSGSRSV1>
<BANKMSGSRSV1><STMTTRNRS><STMTRS><CURDEF>BRL</CURDEF>
<BANKACCTFROM><BANKID>0260</BANKID><ACCTID>111111-0</ACCTID><ACCTTYPE>CHECKING</ACCTTYPE></BANKACCTFROM>
<BANKTRANLIST><DTSTART>20260801</DTSTART><DTEND>20260831</DTEND>
<STMTTRN><TRNTYPE>CREDIT</TRNTYPE><DTPOSTED>20260801</DTPOSTED><TRNAMT>2000.00</TRNAMT><FITID>sal-1</FITID><MEMO>Transferência recebida pelo Pix - Empresa Exemplo Ltda</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260805</DTPOSTED><TRNAMT>-500.00</TRNAMT><FITID>pix-self-1</FITID><MEMO>Transferência enviada pelo Pix - Maria Exemplo Silva - 000.000.000-00</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260806</DTPOSTED><TRNAMT>-350.00</TRNAMT><FITID>fatura-nu-1</FITID><MEMO>Pagamento de fatura</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260807</DTPOSTED><TRNAMT>-200.00</TRNAMT><FITID>rdb-out-1</FITID><MEMO>Aplicação RDB</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260810</DTPOSTED><TRNAMT>-50.00</TRNAMT><FITID>compra-1</FITID><MEMO>Compra no débito - PADARIA EXEMPLO</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>CREDIT</TRNTYPE><DTPOSTED>20260810</DTPOSTED><TRNAMT>50.00</TRNAMT><FITID>compra-1:reversal</FITID><MEMO>Estorno - PADARIA EXEMPLO</MEMO></STMTTRN>
</BANKTRANLIST>
<LEDGERBAL><BALAMT>953.00</BALAMT><DTASOF>20260831</DTASOF></LEDGERBAL>
<BALLIST><BAL><NAME>RENDIMENTO LIQUIDO</NAME><VALUE>3.00</VALUE></BAL></BALLIST>
</STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>"#
}

fn nubank_card_ofx() -> &'static str {
    r#"OFXHEADER:100
DATA:OFXSGML
VERSION:102
ENCODING:USASCII
CHARSET:1252
<OFX>
<SIGNONMSGSRSV1><SONRS><FI><ORG>NU PAGAMENTOS S.A.</ORG><FID>260</FID></FI></SONRS></SIGNONMSGSRSV1>
<CREDITCARDMSGSRSV1><CCSTMTTRNRS><CCSTMTRS><CURDEF>BRL</CURDEF>
<CCACCTFROM><ACCTID>card-uuid-sintetico</ACCTID></CCACCTFROM>
<BANKTRANLIST><DTSTART>20260801</DTSTART><DTEND>20260828</DTEND>
<STMTTRN><TRNTYPE>CREDIT</TRNTYPE><DTPOSTED>20260806</DTPOSTED><TRNAMT>350.00</TRNAMT><FITID>cc-pay-1</FITID><MEMO>Pagamento recebido</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260812</DTPOSTED><TRNAMT>-100.00</TRNAMT><FITID>shared-fitid</FITID><MEMO>Cloud Intl</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260812</DTPOSTED><TRNAMT>-3.50</TRNAMT><FITID>shared-fitid</FITID><MEMO>IOF de "Cloud Intl"</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260815</DTPOSTED><TRNAMT>-80.00</TRNAMT><FITID>parcela-fitid</FITID><MEMO>Passagem Aerea - Parcela 1/3</MEMO></STMTTRN>
</BANKTRANLIST>
<LEDGERBAL><BALAMT>-183.50</BALAMT><DTASOF>20260828</DTASOF></LEDGERBAL>
</CCSTMTRS></CCSTMTTRNRS></CREDITCARDMSGSRSV1></OFX>"#
}

fn mp_checking_csv() -> &'static str {
    "INITIAL_BALANCE;CREDITS;DEBITS;FINAL_BALANCE\n\
0,00;500,50;-300,00;200,50\n\
\n\
RELEASE_DATE;TRANSACTION_TYPE;REFERENCE_ID;TRANSACTION_NET_AMOUNT;PARTIAL_BALANCE\n\
05-08-2026;Pix recebido Maria Exemplo Silva;555001;500,00;500,00\n\
06-08-2026;Dinheiro reservado Reserva Viagem;555002;-300,00;200,00\n\
07-08-2026;Rendimentos ;555003;0,50;200,50\n"
}

fn inter_card_csv_part1() -> &'static str {
    "\u{feff}\"Data\",\"Lançamento\",\"Categoria\",\"Tipo\",\"Valor\"\n\
\"29/06/2026\",\"DL          *UberRides Sao Paulo     BRA\",\"TRANSPORTE\",\"Compra à vista\",\"R$\u{a0}12,58\"\n\
\"29/06/2026\",\"DL          *UberRides Sao Paulo     BRA\",\"TRANSPORTE\",\"Compra à vista\",\"R$\u{a0}12,58\"\n\
\"25/06/2026\",\"MERCADO EXEMPLO\",\"COMPRAS\",\"Compra à vista\",\"R$\u{a0}45,00\"\n"
}

fn inter_card_csv_part2() -> &'static str {
    "\u{feff}\"Data\",\"Lançamento\",\"Categoria\",\"Tipo\",\"Valor\"\n\
\"02/07/2026\",\"IOF INTERNACIONAL\",\"OUTROS\",\"Compra à vista\",\"R$\u{a0}2,63\"\n\
\"29/06/2026\",\"DL          *UberRides Sao Paulo     BRA\",\"TRANSPORTE\",\"Compra à vista\",\"R$\u{a0}12,58\"\n\
\"29/06/2026\",\"DL          *UberRides Sao Paulo     BRA\",\"TRANSPORTE\",\"Compra à vista\",\"R$\u{a0}12,58\"\n"
}

#[laravel::test]
async fn multi_file_upload_preview_confirm_pairs_transfers_and_checks_balances(app: Application) {
    // Upload simultâneo de 3 arquivos (Nubank conta + Nubank cartão + Mercado Pago conta)
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(
                nubank_checking_ofx().as_bytes().to_vec(),
                "NU_111111_01AGO2026_31AGO2026.ofx",
            ),
        )
        .attach(
            "files[]",
            Attachment::from_data(nubank_card_ofx().as_bytes().to_vec(), "Nubank_2026-09-08.ofx"),
        )
        .attach(
            "files[]",
            Attachment::from_data(mp_checking_csv().as_bytes().to_vec(), "account_statement-01.csv"),
        )
        .form([("owner_name", "Maria Exemplo Silva")])
        .await
        .assert_redirect();

    // Na prévia, nenhum lançamento foi gravado ainda
    assert_eq!(BankMovement::query().count().await.unwrap(), 0);
    let batches = ImportBatch::query()
        .filter(ImportBatch::kind.eq(ImportKind::BankStatement))
        .order_by(ImportBatch::id)
        .get()
        .await
        .unwrap();
    assert_eq!(batches.len(), 3);
    assert!(batches.iter().all(|b| b.status == ImportStatus::Preview));

    // Tela de prévia renderiza corretamente
    via_proxy(app.get(format!("/statements/imports/{}", batches[0].id)))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Statements/Preview")
        .has("items");

    // Confirma o grupo inteiro em um único POST
    via_proxy(app.post(format!("/statements/imports/{}/confirm", batches[0].id)))
        .await
        .assert_redirect();

    // 7 Nubank conta (inclui rendimento líquido do BALLIST) + 4 Nubank cartão + 3 MP conta = 14
    assert_eq!(BankMovement::query().count().await.unwrap(), 14);
    assert_eq!(
        Transaction::query().count().await.unwrap(),
        0,
        "ledger de investimentos intacto"
    );

    // Confere pareamentos:
    // 1) Pix 500,00 (Nubank -> MP) pareado com transfer_group_id
    // 2) Pagamento de fatura 350,00 (Nubank conta -> Nubank cartão) pareado com transfer_group_id
    let paired = BankMovement::query()
        .filter(BankMovement::transfer_group_id.is_not_null())
        .get()
        .await
        .unwrap();
    assert_eq!(paired.len(), 4, "2 pares = 4 movimentações pareadas");
    assert!(paired.iter().all(|m| m.is_internal_transfer));

    // RDB e Dinheiro reservado marcados como transferência interna
    let internals = BankMovement::query()
        .filter(BankMovement::is_internal_transfer.eq(true))
        .count()
        .await
        .unwrap();
    assert_eq!(internals, 6, "4 pareadas + 1 Aplicação RDB + 1 Dinheiro reservado");

    // Conferência de saldo gravada: Nubank conta (953.00 vs 953.00 -> diff 0), MP (200.50 vs 200.50 -> diff 0),
    // Nubank cartão (soma = +350 - 183.50 = +166.50 vs LEDGERBAL -183.50 -> diferença registrada!)
    let checks = StatementBalanceCheck::query().get().await.unwrap();
    assert_eq!(checks.len(), 3);

    let nu_checking = Account::query()
        .filter(Account::account_number.eq("111111-0"))
        .first()
        .await
        .unwrap()
        .unwrap();
    let nu_check = checks.iter().find(|c| c.account_id == nu_checking.id).unwrap();
    assert_eq!(nu_check.reported_balance.normalized(), dec("953"));
    // O rendimento do BALLIST entra como lançamento, então o saldo calculado fecha com o arquivo.
    assert_eq!(nu_check.computed_balance.normalized(), dec("953"));
    assert!(nu_check.difference.normalized().is_zero());

    let nu_card = Account::query()
        .filter(Account::kind.eq(AccountKind::CreditCard))
        .first()
        .await
        .unwrap()
        .unwrap();
    let card_check = checks.iter().find(|c| c.account_id == nu_card.id).unwrap();
    assert_eq!(card_check.reported_balance.normalized(), dec("-183.5"));
    assert_eq!(card_check.difference.normalized(), dec("350"));

    // Fatura criada no cartão Nubank
    let stmts = CreditCardStatement::query()
        .filter(CreditCardStatement::account_id.eq(nu_card.id))
        .get()
        .await
        .unwrap();
    assert_eq!(stmts.len(), 1);
    assert_eq!(stmts[0].cycle_month, "2026-09");

    // Reimportar os mesmos arquivos não duplica nada
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(
                nubank_checking_ofx().as_bytes().to_vec(),
                "NU_111111_01AGO2026_31AGO2026.ofx",
            ),
        )
        .await
        .assert_redirect();
    let latest = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", latest.id)))
        .await
        .assert_redirect();
    assert_eq!(BankMovement::query().count().await.unwrap(), 14);

    // Tela principal de extratos renderiza com sucesso
    via_proxy(app.get("/statements"))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Statements/Index")
        .has("accounts")
        .has("movements");
}

#[laravel::test]
async fn overlapping_inter_csvs_keep_identical_same_day_rows_without_duplicating_overlap(app: Application) {
    // 1º arquivo: 2 corridas idênticas em 29/06 + 1 compra em 25/06 = 3 linhas
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(inter_card_csv_part1().as_bytes().to_vec(), "inter-part1.csv"),
        )
        .await
        .assert_redirect();
    let b1 = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", b1.id)))
        .await
        .assert_redirect();
    assert_eq!(BankMovement::query().count().await.unwrap(), 3);

    // 2º arquivo sobreposto: mesmas 2 corridas em 29/06 + 1 IOF em 02/07 => só 1 novo!
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(inter_card_csv_part2().as_bytes().to_vec(), "inter-part2.csv"),
        )
        .await
        .assert_redirect();
    let b2 = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", b2.id)))
        .await
        .assert_redirect();

    let all = BankMovement::query().get().await.unwrap();
    assert_eq!(all.len(), 4, "3 do primeiro + 1 IOF novo; 2 sobrepostos descartados");
    assert_eq!(all.iter().filter(|m| m.kind == BankMovementKind::Iof).count(), 1);
    assert!(all.iter().all(|m| m.source == MovementSource::File));
}

#[laravel::test]
async fn manual_edit_locks_fields_and_soft_delete_blocks_recreation(app: Application) {
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(mp_checking_csv().as_bytes().to_vec(), "account_statement-01.csv"),
        )
        .await
        .assert_redirect();
    let b1 = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", b1.id)))
        .await
        .assert_redirect();

    let movements = BankMovement::query().order_by(BankMovement::id).get().await.unwrap();
    let first = &movements[0];
    let second = &movements[1];

    // Edita categoria e descrição do primeiro
    via_proxy(app.patch(format!("/statements/movements/{}", first.id)))
        .json(json!({
            "description_normalized": "Pix ajustado manualmente",
            "category": "services",
            "is_internal_transfer": true
        }))
        .await
        .assert_redirect();

    // Exclui logicamente o segundo
    via_proxy(app.delete(format!("/statements/movements/{}", second.id)))
        .await
        .assert_redirect();

    // Reimporta o mesmo arquivo
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(mp_checking_csv().as_bytes().to_vec(), "account_statement-01.csv"),
        )
        .await
        .assert_redirect();
    let b2 = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", b2.id)))
        .await
        .assert_redirect();

    let reloaded_first = BankMovement::find(first.id).await.unwrap().unwrap();
    assert_eq!(reloaded_first.description_normalized, "Pix ajustado manualmente");
    assert_eq!(reloaded_first.category.as_deref(), Some("services"));
    assert!(reloaded_first.manually_edited);

    let active_count = BankMovement::query()
        .filter(BankMovement::deleted_at.is_null())
        .count()
        .await
        .unwrap();
    assert_eq!(active_count, 2, "registro excluído à mão não é recriado");
}

#[laravel::test]
async fn console_command_imports_files_idempotently_and_writes_report(app: Application) {
    let dir = std::env::temp_dir().join(format!("patrimonio-stmt-cli-{}", laravel::str::uuid()));
    std::fs::create_dir_all(&dir).unwrap();
    let f1 = dir.join("NU_111111_01AGO2026_31AGO2026.ofx");
    let f2 = dir.join("account_statement-01.csv");
    let report = dir.join("conferencia.md");
    std::fs::write(&f1, nubank_checking_ofx()).unwrap();
    std::fs::write(&f2, mp_checking_csv()).unwrap();

    app.command_args([
        "statements:import",
        f1.to_str().unwrap(),
        f2.to_str().unwrap(),
        "--owner",
        "Maria Exemplo Silva",
        "--report",
        report.to_str().unwrap(),
    ])
    .await
    .assert_successful();

    assert_eq!(BankMovement::query().count().await.unwrap(), 10);
    let report_text = std::fs::read_to_string(&report).unwrap();
    assert!(report_text.contains("Conferência de Importação"));
    assert!(report_text.contains("Nubank — Conta corrente"));
    assert!(report_text.contains("Mercado Pago — Conta corrente"));

    // Segunda execução é 100% idempotente
    app.command_args(["statements:import", f1.to_str().unwrap(), f2.to_str().unwrap()])
        .await
        .assert_successful();
    assert_eq!(BankMovement::query().count().await.unwrap(), 10);

    let _ = std::fs::remove_dir_all(&dir);
}

#[laravel::test]
async fn explicit_account_validation_and_same_bank_account_isolation(app: Application) {
    // Cria primeira conta Nubank (111111-0) importando extrato
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(nubank_checking_ofx().as_bytes().to_vec(), "NU_111111_01AGO2026.ofx"),
        )
        .await
        .assert_redirect();
    let b1 = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", b1.id)))
        .await
        .assert_redirect();

    let acc1 = Account::query()
        .filter(Account::account_number.eq("111111-0"))
        .first()
        .await
        .unwrap()
        .unwrap();

    // 1. Segundo extrato do MESMO banco (0260), mas com outro número de conta (222222-9),
    //    NÃO pode cair na conta 111111-0 — deve criar uma conta separada!
    let second_acc_ofx = nubank_checking_ofx().replace("111111-0", "222222-9");
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(second_acc_ofx.as_bytes().to_vec(), "NU_222222_01AGO2026.ofx"),
        )
        .await
        .assert_redirect();
    let b2 = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    via_proxy(app.post(format!("/statements/imports/{}/confirm", b2.id)))
        .await
        .assert_redirect();

    let checking_accounts = Account::query()
        .filter(Account::kind.eq(AccountKind::Checking) & Account::deleted_at.is_null())
        .get()
        .await
        .unwrap();
    assert!(
        checking_accounts
            .iter()
            .any(|a| a.account_number.as_deref() == Some("222222-9")),
        "deve criar conta separada para outro número no mesmo banco"
    );

    // 2. Upload de 2 arquivos com `account_id` explícito deve ser rejeitado na validação
    let acc1_id_str = acc1.id.to_string();
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(nubank_checking_ofx().as_bytes().to_vec(), "a.ofx"),
        )
        .attach(
            "files[]",
            Attachment::from_data(nubank_card_ofx().as_bytes().to_vec(), "b.ofx"),
        )
        .form([("account_id", acc1_id_str.as_str())])
        .await
        .assert_redirect();
    // Nenhum novo batch criado para o upload rejeitado
    let latest_after_multi = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(latest_after_multi.id, b2.id);

    // 3. Upload de fatura de cartão forçando `account_id` de conta corrente deve falhar sem criar lote
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(nubank_card_ofx().as_bytes().to_vec(), "Nubank_2026-09-08.ofx"),
        )
        .form([("account_id", acc1_id_str.as_str())])
        .await
        .assert_redirect();
    let latest_after_mismatch = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(latest_after_mismatch.id, b2.id);

    // 4. Upload com conta soft-deletada deve ser rejeitado
    let mut deleted_acc = acc1.clone();
    laravel::model::update!(deleted_acc {
        deleted_at: laravel::now(),
    })
    .await
    .unwrap();
    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(nubank_checking_ofx().as_bytes().to_vec(), "c.ofx"),
        )
        .form([("account_id", acc1_id_str.as_str())])
        .await
        .assert_redirect();
    let latest_after_deleted = ImportBatch::query()
        .order_by(ImportBatch::id.desc())
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(latest_after_deleted.id, b2.id);
}

#[laravel::test]
async fn transfer_pairing_respects_owner_locks_and_unlinks_peer_on_delete_or_unmark(app: Application) {
    // 1. Pix de saída para terceiro no banco A e Pix de entrada do mesmo terceiro no banco B:
    //    NÃO podem ser pareados como transferência interna!
    let bank_a_ofx = r#"OFXHEADER:100
DATA:OFXSGML
<OFX><SIGNONMSGSRSV1><SONRS><FI><ORG>NU PAGAMENTOS S.A.</ORG><FID>260</FID></FI></SONRS></SIGNONMSGSRSV1>
<BANKMSGSRSV1><STMTTRNRS><STMTRS><CURDEF>BRL</CURDEF>
<BANKACCTFROM><BANKID>0260</BANKID><ACCTID>333333-1</ACCTID></BANKACCTFROM>
<BANKTRANLIST><DTSTART>20260901</DTSTART><DTEND>20260930</DTEND>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260910</DTPOSTED><TRNAMT>-120.00</TRNAMT><FITID>p-terc-out</FITID><MEMO>Transferência enviada pelo Pix - Carlos Terceiro Exemplo - 111.222.333-44</MEMO></STMTTRN>
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260912</DTPOSTED><TRNAMT>-250.00</TRNAMT><FITID>p-own-out</FITID><MEMO>Transferência enviada pelo Pix - Ana Paula Titular - 999.888.777-66</MEMO></STMTTRN>
</BANKTRANLIST><LEDGERBAL><BALAMT>-370.00</BALAMT><DTASOF>20260930</DTASOF></LEDGERBAL>
</STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>"#;

    let bank_b_csv = "INITIAL_BALANCE;CREDITS;DEBITS;FINAL_BALANCE\n0,00;370,00;0,00;370,00\n\n\
RELEASE_DATE;TRANSACTION_TYPE;REFERENCE_ID;TRANSACTION_NET_AMOUNT;PARTIAL_BALANCE\n\
10-09-2026;Pix recebido Carlos Terceiro Exemplo;90001;120,00;120,00\n\
12-09-2026;Pix recebido Ana Paula Titular;90002;250,00;370,00\n";

    via_proxy(app.post("/statements/imports"))
        .attach(
            "files[]",
            Attachment::from_data(bank_a_ofx.as_bytes().to_vec(), "nu.ofx"),
        )
        .attach(
            "files[]",
            Attachment::from_data(bank_b_csv.as_bytes().to_vec(), "mp.csv"),
        )
        .form([("owner_name", "Ana Paula Titular")])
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

    let all = BankMovement::query().order_by(BankMovement::id).get().await.unwrap();
    assert_eq!(all.len(), 4);

    // Pix de terceiro (120) NÃO foi pareado nem marcado como interno
    let third_party: Vec<_> = all
        .iter()
        .filter(|m| m.description_original.contains("Carlos Terceiro"))
        .collect();
    assert_eq!(third_party.len(), 2);
    assert!(
        third_party
            .iter()
            .all(|m| !m.is_internal_transfer && m.transfer_group_id.is_none())
    );

    // Pix da titular (250) FOI pareado com transfer_group_id compartilhado
    let own_pix: Vec<_> = all
        .iter()
        .filter(|m| m.description_original.contains("Ana Paula Titular"))
        .collect();
    assert_eq!(own_pix.len(), 2);
    assert!(own_pix[0].transfer_group_id.is_some());
    assert_eq!(own_pix[0].transfer_group_id, own_pix[1].transfer_group_id);

    // Desmarcar `is_internal_transfer = false` em uma ponta limpa `transfer_group_id` e restaura `kind` da outra ponta
    via_proxy(app.patch(format!("/statements/movements/{}", own_pix[0].id)))
        .json(serde_json::json!({ "is_internal_transfer": false }))
        .await
        .assert_redirect();

    let leg_a = BankMovement::find_or_fail(own_pix[0].id).await.unwrap();
    let leg_b = BankMovement::find_or_fail(own_pix[1].id).await.unwrap();
    assert!(!leg_a.is_internal_transfer);
    assert!(leg_a.transfer_group_id.is_none());
    assert!(!leg_b.is_internal_transfer);
    assert!(leg_b.transfer_group_id.is_none());
    assert_eq!(leg_b.kind, BankMovementKind::Income);

    // Reexecutar pareamento respeita `locked_fields` na ponta desmarcada à mão (não repareia!)
    via_proxy(app.post("/statements/transfers/pair"))
        .json(serde_json::json!({ "owner_name": "Ana Paula Titular" }))
        .await
        .assert_redirect();
    let leg_a_after = BankMovement::find_or_fail(own_pix[0].id).await.unwrap();
    assert!(!leg_a_after.is_internal_transfer);
    assert!(leg_a_after.transfer_group_id.is_none());
}
