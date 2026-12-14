//! Exportação da carteira para planilha.
//!
//! CSV no padrão do Excel em pt-BR (`;` e vírgula decimal); XLSX com números como número,
//! para que somas e gráficos funcionem sem converter texto.

use laravel::numeric::Decimal;
use laravel::time::civil::Date;
use rust_xlsxwriter::{ExcelDateTime, Format, Workbook, XlsxError};

use crate::services::portfolio::Holding;

const HEADERS: [&str; 12] = [
    "Ativo",
    "Nome",
    "Classe",
    "Contas",
    "Quantidade",
    "Preço médio",
    "Custo total",
    "Último preço",
    "Data do preço",
    "Valor",
    "Resultado (R$)",
    "Resultado (%)",
];

/// Mesmos rótulos de `resources/js/lib/labels.ts`.
fn class_label(class: &str) -> &str {
    match class {
        "stock" => "Ação",
        "fii" => "FII",
        "etf" => "ETF",
        "bdr" => "BDR",
        "fixed_income" => "Renda fixa",
        "cdi_box" => "Caixinha CDI",
        "crypto" => "Cripto",
        "currency" => "Moeda",
        "other" => "Outros",
        other => other,
    }
}

pub fn csv(holdings: &[Holding]) -> String {
    // O BOM faz o Excel abrir o arquivo como UTF-8 (acentos corretos).
    let mut out = String::from("\u{FEFF}");
    out.push_str(&HEADERS.join(";"));
    out.push_str("\r\n");

    for holding in holdings {
        let percent = holding
            .result_pct
            .as_ref()
            .map(|pct| (pct.clone() * Decimal::from(100)).round(2));
        let fields = [
            text(&holding.symbol),
            text(&holding.name),
            text(class_label(&holding.class)),
            text(&holding.accounts),
            number(Some(&holding.quantity)),
            number(Some(&holding.avg_price)),
            number(Some(&holding.total_cost)),
            number(holding.last_price.as_ref()),
            holding.price_on.map(br_date).unwrap_or_default(),
            number(holding.market_value.as_ref()),
            number(holding.result.as_ref()),
            number(percent.as_ref()),
        ];
        out.push_str(&fields.join(";"));
        out.push_str("\r\n");
    }
    out
}

/// "1234.5" → "1234,5": sem separador de milhar, que confundiria a importação.
fn number(value: Option<&Decimal>) -> String {
    value
        .map(|v| v.normalized().to_string().replace('.', ","))
        .unwrap_or_default()
}

fn text(value: &str) -> String {
    let prefix = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        "'"
    } else {
        ""
    };
    if value.contains([';', '"', '\n', '\r']) {
        format!("\"{prefix}{}\"", value.replace('"', "\"\""))
    } else {
        format!("{prefix}{value}")
    }
}

fn br_date(date: Date) -> String {
    format!("{:02}/{:02}/{}", date.day(), date.month(), date.year())
}

pub fn xlsx(holdings: &[Holding]) -> Result<Vec<u8>, XlsxError> {
    let header = Format::new().set_bold();
    let money = Format::new().set_num_format("\"R$\" #,##0.00");
    let integer = Format::new().set_num_format("#,##0");
    let fractional = Format::new().set_num_format("#,##0.##########");
    let percent = Format::new().set_num_format("0.00%");
    let date = Format::new().set_num_format("dd/mm/yyyy");

    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    sheet.set_name("Carteira")?;

    for (col, title) in (0u16..).zip(HEADERS) {
        sheet.write_string_with_format(0, col, title, &header)?;
    }

    for (row, holding) in (1u32..).zip(holdings) {
        sheet.write_string(row, 0, &holding.symbol)?;
        sheet.write_string(row, 1, &holding.name)?;
        sheet.write_string(row, 2, class_label(&holding.class))?;
        sheet.write_string(row, 3, &holding.accounts)?;

        let quantity = if holding.quantity.is_integer() {
            &integer
        } else {
            &fractional
        };
        let numbers = [
            (4, Some(&holding.quantity), quantity),
            (5, Some(&holding.avg_price), &money),
            (6, Some(&holding.total_cost), &money),
            (7, holding.last_price.as_ref(), &money),
            (9, holding.market_value.as_ref(), &money),
            (10, holding.result.as_ref(), &money),
            (11, holding.result_pct.as_ref(), &percent),
        ];
        for (col, value, format) in numbers {
            if let Some(value) = value.and_then(Decimal::to_f64) {
                sheet.write_number_with_format(row, col, value, format)?;
            }
        }

        if let Some(on) = holding.price_on {
            let excel_date = ExcelDateTime::from_ymd(on.year() as u16, on.month() as u8, on.day() as u8)?;
            sheet.write_datetime_with_format(row, 8, &excel_date, &date)?;
        }
    }

    sheet.set_freeze_panes(1, 1)?;
    sheet.autofit();
    workbook.save_to_buffer()
}
