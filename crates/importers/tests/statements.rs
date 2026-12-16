use std::collections::HashSet;

use chrono::NaiveDate;
use importers::statements::mercado_pago_pdf::parse_extracted_text;
use importers::statements::{
    MovementKind, ParsedAccountKind, StatementFormat, TransferCandidateKind, detect_and_parse,
};
use rust_decimal_macros::dec;

#[test]
fn parses_nubank_credit_card_ofx_with_repeated_fitid_installments_iof_and_credits() {
    // Declara CHARSET:1252, mas contém acentos UTF-8 (como o OFX real do Nubank cartão),
    // além de FITID repetido entre compra+IOF e entre parcelas de faturas diferentes.
    let ofx_jan = r#"OFXHEADER:100
DATA:OFXSGML
VERSION:102
ENCODING:USASCII
CHARSET:1252
<OFX>
<SIGNONMSGSRSV1><SONRS><FI><ORG>NU PAGAMENTOS S.A.</ORG><FID>260</FID></FI></SONRS></SIGNONMSGSRSV1>
<CREDITCARDMSGSRSV1><CCSTMTTRNRS><CCSTMTRS>
<CURDEF>BRL</CURDEF>
<CCACCTFROM><ACCTID>11111111-2222-3333-4444-555555555555</ACCTID></CCACCTFROM>
<BANKTRANLIST>
<DTSTART>20251201000000[-3:BRT]</DTSTART>
<DTEND>20251228000000[-3:BRT]</DTEND>
<STMTTRN>
<TRNTYPE>CREDIT</TRNTYPE>
<DTPOSTED>20251220000000[-3:BRT]</DTPOSTED>
<TRNAMT>400.00</TRNAMT>
<FITID>pay-001</FITID>
<MEMO>Pagamento recebido</MEMO>
</STMTTRN>
<STMTTRN>
<TRNTYPE>CREDIT</TRNTYPE>
<DTPOSTED>20251221000000[-3:BRT]</DTPOSTED>
<TRNAMT>35.50</TRNAMT>
<FITID>cred-001</FITID>
<MEMO>Crédito de "Loja Exemplo"</MEMO>
</STMTTRN>
<STMTTRN>
<TRNTYPE>DEBIT</TRNTYPE>
<DTPOSTED>20251215000000[-3:BRT]</DTPOSTED>
<TRNAMT>-100.00</TRNAMT>
<FITID>shared-fitid-iof</FITID>
<MEMO>Cloud Service Intl</MEMO>
</STMTTRN>
<STMTTRN>
<TRNTYPE>DEBIT</TRNTYPE>
<DTPOSTED>20251215000000[-3:BRT]</DTPOSTED>
<TRNAMT>-3.50</TRNAMT>
<FITID>shared-fitid-iof</FITID>
<MEMO>IOF de "Cloud Service Intl"</MEMO>
</STMTTRN>
<STMTTRN>
<TRNTYPE>DEBIT</TRNTYPE>
<DTPOSTED>20251210000000[-3:BRT]</DTPOSTED>
<TRNAMT>-120.00</TRNAMT>
<FITID>shared-fitid-parcela</FITID>
<MEMO>Companhia Aerea - Parcela 1/5</MEMO>
</STMTTRN>
</BANKTRANLIST>
<LEDGERBAL><BALAMT>-223.50</BALAMT><DTASOF>20251228000000[-3:BRT]</DTASOF></LEDGERBAL>
</CCSTMTRS></CCSTMTTRNRS></CREDITCARDMSGSRSV1>
</OFX>"#;

    let ofx_feb = ofx_jan
        .replace("20251210000000", "20260110000000")
        .replace("Parcela 1/5", "Parcela 2/5")
        .replace("-223.50", "-343.50")
        .replace("20251228000000", "20260128000000");

    let jan = detect_and_parse("Nubank_2026-01-04.ofx", ofx_jan.as_bytes()).expect("parse jan");
    assert_eq!(jan.format, StatementFormat::OfxCreditCard);
    assert_eq!(jan.account_kind, ParsedAccountKind::CreditCard);
    assert_eq!(jan.institution_hint.as_deref(), Some("Nubank"));
    assert_eq!(jan.entries.len(), 5);
    assert_eq!(jan.statement_cycle.as_ref().unwrap().cycle_month, "2026-01");
    assert_eq!(
        jan.statement_cycle.as_ref().unwrap().due_date,
        Some(NaiveDate::from_ymd_opt(2026, 1, 4).unwrap())
    );
    assert_eq!(jan.balance_info.as_ref().unwrap().reported_balance, dec!(-223.50));

    // Compra e IOF com o mesmo FITID têm dedupe_seed distintos e tipos corretos
    let cloud = jan
        .entries
        .iter()
        .find(|e| e.description_original == "Cloud Service Intl")
        .unwrap();
    let iof = jan.entries.iter().find(|e| e.kind == MovementKind::Iof).unwrap();
    assert_eq!(cloud.external_id, iof.external_id);
    assert_ne!(cloud.dedupe_seed, iof.dedupe_seed);

    // Crédito com acento UTF-8 preservado e classificado como estorno
    let refund = jan.entries.iter().find(|e| e.kind == MovementKind::CardRefund).unwrap();
    assert!(refund.description_original.contains("Crédito"));
    assert_eq!(refund.amount, dec!(35.50));

    // Pagamento recebido é candidato a transferência interna
    let pay = jan
        .entries
        .iter()
        .find(|e| e.kind == MovementKind::CardPayment)
        .unwrap();
    assert_eq!(pay.transfer_candidate, Some(TransferCandidateKind::CardPaymentReceived));

    // Parcela 1/5 vs Parcela 2/5 com mesmo FITID têm dedupe_seed distintos
    let p1 = jan.entries.iter().find(|e| e.installment_number == Some(1)).unwrap();
    assert_eq!(p1.installment_total, Some(5));

    let feb = detect_and_parse("Nubank_2026-02-08.ofx", ofx_feb.as_bytes()).expect("parse feb");
    let p2 = feb.entries.iter().find(|e| e.installment_number == Some(2)).unwrap();
    assert_eq!(p1.external_id, p2.external_id);
    assert_ne!(p1.dedupe_seed, p2.dedupe_seed);
}

#[test]
fn parses_nubank_checking_ofx_with_rdb_reversal_and_ballist_yield_and_true_cp1252() {
    // Inclui byte real Windows-1252 (`0xE9` = é) para garantir fallback de charset.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(
        b"OFXHEADER:100\nDATA:OFXSGML\nCHARSET:1252\n<OFX>\
<SIGNONMSGSRSV1><SONRS><FI><ORG>NU PAGAMENTOS S.A.</ORG><FID>260</FID></FI></SONRS></SIGNONMSGSRSV1>\
<BANKMSGSRSV1><STMTTRNRS><STMTRS><CURDEF>BRL</CURDEF>\
<BANKACCTFROM><BANKID>0260</BANKID><ACCTID>999999-1</ACCTID></BANKACCTFROM>\
<BANKTRANLIST><DTSTART>20260801</DTSTART><DTEND>20260831</DTEND>\
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260805</DTPOSTED><TRNAMT>-500.00</TRNAMT><FITID>rdb-1</FITID><MEMO>Aplica\xe7\xe3o RDB</MEMO></STMTTRN>\
<STMTTRN><TRNTYPE>CREDIT</TRNTYPE><DTPOSTED>20260810</DTPOSTED><TRNAMT>200.00</TRNAMT><FITID>rdb-2</FITID><MEMO>Resgate RDB</MEMO></STMTTRN>\
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260812</DTPOSTED><TRNAMT>-223.50</TRNAMT><FITID>fat-1</FITID><MEMO>Pagamento de fatura</MEMO></STMTTRN>\
<STMTTRN><TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260815</DTPOSTED><TRNAMT>-45.00</TRNAMT><FITID>pix-9</FITID><MEMO>Transfer\xeancia enviada pelo Pix - Maria Teste - 000.000.000-00</MEMO></STMTTRN>\
<STMTTRN><TRNTYPE>CREDIT</TRNTYPE><DTPOSTED>20260815</DTPOSTED><TRNAMT>45.00</TRNAMT><FITID>pix-9:reversal</FITID><MEMO>Estorno - Transfer\xeancia enviada pelo Pix</MEMO></STMTTRN>\
</BANKTRANLIST>\
<LEDGERBAL><BALAMT>503.00</BALAMT><DTASOF>20260831</DTASOF></LEDGERBAL>\
<BALLIST><BAL><NAME>RENDIMENTO LIQUIDO</NAME><VALUE>3.00</VALUE></BAL></BALLIST>\
</STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>",
    );

    let parsed = detect_and_parse("NU_999999_01AGO2026_31AGO2026.ofx", &bytes).expect("parse nubank bank");
    assert_eq!(parsed.format, StatementFormat::OfxBank);
    assert_eq!(parsed.account_kind, ParsedAccountKind::Checking);
    assert_eq!(parsed.bank_code.as_deref(), Some("0260"));
    assert_eq!(parsed.account_number.as_deref(), Some("999999-1"));
    // 5 lançamentos + o rendimento líquido do BALLIST, lançado no fim do período com chave por mês
    assert_eq!(parsed.entries.len(), 6);
    let ballist = parsed.entries.last().unwrap();
    assert_eq!(ballist.amount, dec!(3.00));
    assert_eq!(ballist.posted_on, NaiveDate::from_ymd_opt(2026, 8, 31).unwrap());
    assert_eq!(ballist.dedupe_seed, "ofx_yield:2026-08");
    assert!(
        !parsed
            .warnings
            .iter()
            .any(|w| w.contains("BALLIST") && w.contains("3.00")),
        "esperava aviso de BALLIST, obteve: {:?}",
        parsed.warnings
    );

    let rdb_out = &parsed.entries[0];
    assert_eq!(rdb_out.description_original, "Aplicação RDB");
    assert_eq!(rdb_out.transfer_candidate, Some(TransferCandidateKind::ReserveBox));
    assert_eq!(rdb_out.kind, MovementKind::TransferOut);

    let bill_pay = &parsed.entries[2];
    assert_eq!(bill_pay.transfer_candidate, Some(TransferCandidateKind::BillPayment));

    let pix = &parsed.entries[3];
    assert_eq!(pix.counterparty.as_deref(), Some("Maria Teste"));
    assert_eq!(pix.transfer_candidate, Some(TransferCandidateKind::OwnAccountPix));

    let rev = &parsed.entries[4];
    assert_eq!(rev.external_id.as_deref(), Some("pix-9:reversal"));
    assert_ne!(pix.dedupe_seed, rev.dedupe_seed);
}

#[test]
fn parses_inter_checking_ofx_with_name_and_memo() {
    let ofx = r#"OFXHEADER:100
DATA:OFXSGML
<OFX>
<SIGNONMSGSRSV1><SONRS><FI><ORG>Banco Intermedium S/A</ORG><FID>077</FID></FI></SONRS></SIGNONMSGSRSV1>
<BANKMSGSRSV1><STMTTRNRS><STMTRS><CURDEF>BRL</CURDEF>
<BANKACCTFROM><BANKID>077</BANKID><ACCTID>123456789</ACCTID></BANKACCTFROM>
<BANKTRANLIST><DTSTART>20260101</DTSTART><DTEND>20260131</DTEND>
<STMTTRN>
<TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260110</DTPOSTED><TRNAMT>-150.00</TRNAMT>
<FITID>202601100771</FITID>
<MEMO>Pix enviado: "Cp :10573521-Joao Exemplo Silva"</MEMO>
<NAME>Joao Exemplo Silva</NAME>
</STMTTRN>
<STMTTRN>
<TRNTYPE>DEBIT</TRNTYPE><DTPOSTED>20260102</DTPOSTED><TRNAMT>-89.90</TRNAMT>
<FITID>202601020771</FITID>
<MEMO>Pagamento efetuado: "Debito Automatico Fatura Cartao Inter"</MEMO>
<NAME>Fatura cartão Inter</NAME>
</STMTTRN>
</BANKTRANLIST>
<LEDGERBAL><BALAMT>500.10</BALAMT><DTASOF>20260131</DTASOF></LEDGERBAL>
</STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>"#;

    let parsed = detect_and_parse("Extrato-01-01-2026-a-31-01-2026-OFX.ofx", ofx.as_bytes()).expect("parse inter ofx");
    assert_eq!(parsed.format, StatementFormat::OfxBank);
    assert_eq!(parsed.institution_hint.as_deref(), Some("Inter"));
    assert_eq!(parsed.bank_code.as_deref(), Some("077"));
    assert_eq!(parsed.entries[0].counterparty.as_deref(), Some("Joao Exemplo Silva"));
    assert_eq!(
        parsed.entries[1].transfer_candidate,
        Some(TransferCandidateKind::BillPayment)
    );
}

#[test]
fn parses_inter_card_csv_preserving_same_day_identical_rows_and_deduping_overlapping_periods() {
    // Duas corridas idênticas no mesmo dia + espaço NBSP em "R$\u{a0}12,58" + período sobreposto.
    let csv_part1 = "\u{feff}\"Data\",\"Lançamento\",\"Categoria\",\"Tipo\",\"Valor\"\n\
\"29/06/2026\",\"DL          *UberRides Sao Paulo     BRA\",\"TRANSPORTE\",\"Compra à vista\",\"R$\u{a0}12,58\"\n\
\"29/06/2026\",\"DL          *UberRides Sao Paulo     BRA\",\"TRANSPORTE\",\"Compra à vista\",\"R$\u{a0}12,58\"\n\
\"02/06/2026\",\"PAGTO DEBITO AUTOMATICO\",\"OUTROS\",\"Compra à vista\",\"R$\u{a0}200,00\"\n";

    let csv_part2 = "\u{feff}\"Data\",\"Lançamento\",\"Categoria\",\"Tipo\",\"Valor\"\n\
\"02/07/2026\",\"IOF INTERNACIONAL\",\"OUTROS\",\"Compra à vista\",\"R$\u{a0}2,63\"\n\
\"29/06/2026\",\"DL          *UberRides Sao Paulo     BRA\",\"TRANSPORTE\",\"Compra à vista\",\"R$\u{a0}12,58\"\n\
\"29/06/2026\",\"DL          *UberRides Sao Paulo     BRA\",\"TRANSPORTE\",\"Compra à vista\",\"R$\u{a0}12,58\"\n";

    let p1 = detect_and_parse("inter-from-2026-01-01-to-2026-06-30.csv", csv_part1.as_bytes()).unwrap();
    let p2 = detect_and_parse("inter-from-2026-01-01-to-2026-12-10.csv", csv_part2.as_bytes()).unwrap();

    assert_eq!(p1.format, StatementFormat::InterCardCsv);
    assert_eq!(p1.entries.len(), 3);
    // As duas corridas idênticas no mesmo dia têm seeds diferentes (#1 e #2)
    assert_ne!(p1.entries[0].dedupe_seed, p1.entries[1].dedupe_seed);
    assert_eq!(p1.entries[0].amount, dec!(-12.58));
    assert_eq!(p1.entries[0].category.as_deref(), Some("transport"));

    // Pagamento de fatura no CSV vem positivo (crédito no cartão)
    assert_eq!(p1.entries[2].kind, MovementKind::CardPayment);
    assert_eq!(p1.entries[2].amount, dec!(200.00));

    // Sobreposição: os dois Uber de 29/06 no arquivo 2 geram EXATAMENTE os mesmos seeds do arquivo 1
    let seeds_p1: HashSet<_> = p1.entries.iter().map(|e| e.dedupe_seed.as_str()).collect();
    let overlapping: Vec<_> = p2
        .entries
        .iter()
        .filter(|e| seeds_p1.contains(e.dedupe_seed.as_str()))
        .collect();
    assert_eq!(overlapping.len(), 2);
    assert_eq!(p2.entries[0].kind, MovementKind::Iof);
    assert_eq!(p2.entries[0].amount, dec!(-2.63));
}

#[test]
fn parses_mercado_pago_account_csv_including_empty_file_and_repeated_reference_id() {
    let csv_full = "INITIAL_BALANCE;CREDITS;DEBITS;FINAL_BALANCE\n\
1.000,00;1.091,39;-640,99;1.450,40\n\
\n\
RELEASE_DATE;TRANSACTION_TYPE;REFERENCE_ID;TRANSACTION_NET_AMOUNT;PARTIAL_BALANCE\n\
05-10-2026;Pix recebido Joao Exemplo;100001;1.050,00;2.050,00\n\
05-10-2026;Dinheiro reservado Reserva Teste;100002;-600,00;1.450,00\n\
06-10-2026;Rendimentos ;100003;0,40;1.450,40\n\
07-10-2026;Pagamento LOJA APP;999888;-40,99;1.409,41\n\
08-10-2026;Reembolso de pagamento LOJA APP;999888;40,99;1.450,40\n";

    let parsed = detect_and_parse("account_statement-test.csv", csv_full.as_bytes()).unwrap();
    assert_eq!(parsed.format, StatementFormat::MercadoPagoAccountCsv);
    assert_eq!(parsed.entries.len(), 5);
    assert!(parsed.warnings.is_empty(), "warnings: {:?}", parsed.warnings);

    let bal = parsed.balance_info.as_ref().unwrap();
    assert_eq!(bal.opening_balance, Some(dec!(1000.00)));
    assert_eq!(bal.reported_balance, dec!(1450.40));

    assert_eq!(
        parsed.entries[1].transfer_candidate,
        Some(TransferCandidateKind::ReserveBox)
    );
    assert_eq!(parsed.entries[1].counterparty.as_deref(), Some("Reserva Teste"));
    assert_eq!(parsed.entries[2].kind, MovementKind::Interest);
    // Mesmo REFERENCE_ID em pagamento e reembolso produz seeds distintos
    assert_eq!(parsed.entries[3].external_id, parsed.entries[4].external_id);
    assert_ne!(parsed.entries[3].dedupe_seed, parsed.entries[4].dedupe_seed);

    let csv_empty = "INITIAL_BALANCE;CREDITS;DEBITS;FINAL_BALANCE\n0,00;0,00;0,00;0,00\n\nRELEASE_DATE;TRANSACTION_TYPE;REFERENCE_ID;TRANSACTION_NET_AMOUNT;PARTIAL_BALANCE\n";
    let empty = detect_and_parse("account_statement-empty.csv", csv_empty.as_bytes()).unwrap();
    assert!(empty.entries.is_empty());
    assert!(!empty.warnings.is_empty());
}

#[test]
fn parses_mercado_pago_card_pdf_extracted_text_and_synthetic_pdf_bytes() {
    let synthetic_text = "\
Joao Exemplo Silva
Emitida em: 03/10/2026
Olá, Joao
Essa é sua fatura de outubro
Total a pagar
R$ 301,90
Vence em
07/10/2026
Limite total
R$ 1.600,00
Consumos de 03/09 a 02/10 R$ 301,90
Detalhes de consumo
Movimentações na fatura
Data Movimentações Valor em R$
03/09 Pagamento da fatura de setembro/2026 R$ 399,33
Cartão Visa [************1234]
Data Movimentações Valor em R$
19/09 MERCADOLIVRE*LOJA R$ 125,18
29/09 Compra internacional em CLOUD-AI R$ 97,07
USD 1 = R$ 5.21 USD 18.00
02/08 MP*LOJA Parcela 2 de 6 R$ 79,65
Total R$ 301,90
Parcele a fatura do seu Cartão de Crédito Mercado Pago";

    let parsed = parse_extracted_text("fatura-cartao-mercado-pago-2026-10.pdf", synthetic_text).unwrap();
    assert_eq!(parsed.format, StatementFormat::MercadoPagoCardPdf);
    assert_eq!(parsed.account_number.as_deref(), Some("1234"));
    assert_eq!(parsed.owner_hint.as_deref(), Some("Joao Exemplo Silva"));
    assert!(parsed.warnings.is_empty(), "warnings: {:?}", parsed.warnings);
    assert_eq!(parsed.entries.len(), 4);

    let cycle = parsed.statement_cycle.as_ref().unwrap();
    assert_eq!(cycle.cycle_month, "2026-10");
    assert_eq!(cycle.reported_total, Some(dec!(-301.90)));
    assert_eq!(cycle.credit_limit, Some(dec!(1600.00)));

    let payment = &parsed.entries[0];
    assert_eq!(payment.kind, MovementKind::CardPayment);
    assert_eq!(payment.amount, dec!(399.33));

    let intl = &parsed.entries[2];
    assert_eq!(intl.amount, dec!(-97.07));
    assert_eq!(intl.original_currency.as_deref(), Some("USD"));
    assert_eq!(intl.original_amount, Some(dec!(18.00)));
    assert_eq!(intl.fx_rate, Some(dec!(5.21)));

    let parcela = &parsed.entries[3];
    assert_eq!(parcela.installment_number, Some(2));
    assert_eq!(parcela.installment_total, Some(6));
    // Parcela 2+ entra na fatura no fechamento (fim de "Consumos de ... a ..."), não na data da compra
    assert_ne!(parcela.posted_on, NaiveDate::from_ymd_opt(2026, 8, 2).unwrap());

    // Também testa o caminho binário `%PDF-` via `detect_and_parse` com um PDF sintético mínimo.
    let pdf_bytes = build_minimal_pdf(&[
        "Joao Exemplo Silva",
        "Emitida em: 03/09/2026",
        "Essa e sua fatura de setembro",
        "Total a pagar R$ 79,65",
        "Vence em 08/09/2026",
        "Consumos de 02/08 a 02/09 R$ 79,65",
        "Detalhes de consumo",
        "Cartao Visa [************1234]",
        "02/08 MP*LOJA Parcela 1 de 6 R$ 79,65",
        "Total R$ 79,65",
        "Parcele a fatura do seu Cartao de Credito Mercado Pago",
    ]);
    let from_pdf = detect_and_parse("fatura-sintetica.pdf", &pdf_bytes).expect("parse synthetic pdf");
    assert_eq!(from_pdf.format, StatementFormat::MercadoPagoCardPdf);
    assert_eq!(from_pdf.entries.len(), 1);
    assert_eq!(from_pdf.entries[0].amount, dec!(-79.65));
}

#[test]
fn resolves_old_installment_year_in_mp_pdf_and_avoids_classify_edge_cases() {
    use importers::statements::classify::{classify_bank, classify_card, extract_installment};

    // Parcela 12 de 12 em fatura emitida em 03/08/2026 com compra em 05/08 -> ano deve ser 2025, não 2026!
    let text = "\
Maria Exemplo
Emitida em: 03/08/2026
Essa é sua fatura de agosto
Total a pagar R$ 100,00
Vence em 07/08/2026
Consumos de 03/07 a 02/08 R$ 100,00
Detalhes de consumo
Cartão Visa [************4321]
Data Movimentações Valor em R$
05/08 LOJA ANTIGA Parcela 12 de 12 R$ 100,00
Total R$ 100,00
Parcele a fatura do seu Cartão de Crédito Mercado Pago";
    let parsed = parse_extracted_text("fatura-cartao-mercado-pago-2026-08.pdf", text).unwrap();
    assert_eq!(parsed.entries.len(), 1);
    // Data exibida = fechamento da fatura; a compra (ano anterior) fica na chave de dedupe
    assert_eq!(
        parsed.entries[0].posted_on,
        NaiveDate::from_ymd_opt(2026, 8, 2).unwrap()
    );
    assert!(parsed.entries[0].dedupe_seed.contains("2025-08-05"));

    // "GOOGLE PIXEL" não pode ser classificado como Pix
    let pixel = classify_bank("Compra no débito - GOOGLE PIXEL STORE", dec!(-99.00), None);
    assert_eq!(pixel.transfer_candidate, None);

    // Valor zero no cartão não pode virar CardRefund
    let zero_card = classify_card("Ajuste neutro", dec!(0.00), None, None);
    assert_eq!(zero_card.kind, MovementKind::CardPurchase);

    // "Pagamento Fatura" (Inter Pluggy) e "Dinheiro retirado" (MP Pluggy)
    let inter_bill = classify_bank("Pagamento efetuado - Pagamento Fatura - Fulano", dec!(-200.00), None);
    assert_eq!(inter_bill.transfer_candidate, Some(TransferCandidateKind::BillPayment));
    let mp_withdraw = classify_bank("Dinheiro retirado Reserva Exemplo", dec!(500.00), None);
    assert_eq!(mp_withdraw.transfer_candidate, Some(TransferCandidateKind::ReserveBox));
    assert_eq!(mp_withdraw.counterparty.as_deref(), Some("Reserva Exemplo"));

    // Separador pipe `|` (Nubank Pluggy) e parcelas NuPay / trailing `n/m`
    let nu_pipe = classify_bank("Transferência enviada pelo Pix|FULANO DE TAL", dec!(-50.00), None);
    assert_eq!(nu_pipe.counterparty.as_deref(), Some("FULANO DE TAL"));
    assert_eq!(extract_installment("Farmacia Exemplo - NuPay - 2/3"), Some((2, 3)));
    assert_eq!(extract_installment("SERVICO ASSINATURA 11/12"), Some((11, 12)));
    assert_eq!(extract_installment("Compra realizada em 05/10"), None);
}

fn build_minimal_pdf(lines: &[&str]) -> Vec<u8> {
    let mut stream = String::from("BT\n/F1 10 Tf\n");
    let mut y = 760;
    for line in lines {
        let escaped = line.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        stream.push_str(&format!("1 0 0 1 50 {y} Tm ({escaped}) Tj\n"));
        y -= 18;
    }
    stream.push_str("ET\n");

    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = vec![0usize];

    let objects = vec![
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n".to_string(),
        "4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
        format!(
            "5 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n",
            stream.len(),
            stream
        ),
    ];

    for obj in &objects {
        offsets.push(pdf.len());
        pdf.extend_from_slice(obj.as_bytes());
    }

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for off in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            offsets.len(),
            xref_pos
        )
        .as_bytes(),
    );
    pdf
}
