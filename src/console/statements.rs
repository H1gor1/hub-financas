//! Comando de console para importação em lote de extratos bancários e faturas de cartão.

use std::path::PathBuf;

use laravel::console::{Console, command};
use providers::pluggy::Snapshot;

use crate::services::pluggy::{reconcile, sync as pluggy_sync};
use crate::services::statements::preview::{PreviewOptions, StatementUpload, preview_files};
use crate::services::statements::{confirm, query, save_owner_name};

/// Importa extratos bancários e faturas de cartão (OFX, CSV e PDF) em lote de forma idempotente.
#[command("statements:import")]
pub async fn import_statements(
    /// Caminhos dos arquivos de extrato/fatura (OFX, CSV ou PDF).
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// Força a importação em uma conta específica (padrão: detecção automática).
    #[arg(long)]
    account_id: Option<i64>,
    /// Nome do titular para detectar transferências Pix entre contas próprias.
    #[arg(long)]
    owner: Option<String>,
    /// Apenas gera a prévia sem gravar movimentações.
    #[arg(long)]
    dry_run: bool,
    /// Caminho opcional para gravar relatório Markdown de conferência por conta.
    #[arg(long)]
    report: Option<PathBuf>,
    console: &mut Console,
) -> laravel::Result<u8> {
    if let Some(ref owner_name) = owner
        && !owner_name.trim().is_empty()
    {
        save_owner_name(owner_name).await?;
    }

    let mut buffers: Vec<(String, Vec<u8>)> = Vec::with_capacity(files.len());
    let mut read_errors: Vec<(String, String)> = Vec::new();

    for path in &files {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("arquivo")
            .to_string();
        match tokio::fs::read(path).await {
            Ok(bytes) => buffers.push((name, bytes)),
            Err(err) => {
                console.error(format!("Não foi possível ler {}: {err}", path.display()));
                read_errors.push((name, err.to_string()));
            }
        }
    }

    if buffers.is_empty() {
        console.error("Nenhum arquivo legível informado.");
        return Ok(1);
    }

    let uploads: Vec<StatementUpload<'_>> = buffers
        .iter()
        .map(|(name, bytes)| StatementUpload {
            file_name: name.as_str(),
            bytes: bytes.as_slice(),
        })
        .collect();

    console.info(format!("Analisando {} arquivo(s)...", uploads.len()));
    let preview = preview_files(
        &uploads,
        PreviewOptions {
            account_id,
            owner_name: owner.clone(),
            actor: "cli".to_string(),
        },
    )
    .await?;

    let mut failed = read_errors;
    failed.extend(preview.failed_files.clone());

    for (name, err) in &failed {
        console.warn(format!("Falha ao interpretar {name}: {err}"));
    }

    if preview.batches.is_empty() {
        console.error("Nenhum arquivo reconhecido em formato suportado.");
        return Ok(1);
    }

    let batch_ids: Vec<i64> = preview.batches.iter().map(|b| b.id).collect();
    let mut duplicates_skipped = 0usize;

    if dry_run {
        console.info(format!(
            "Modo --dry-run: {} prévia(s) criada(s), nenhuma movimentação gravada.",
            batch_ids.len()
        ));
    } else {
        let result = confirm::confirm_batches(&batch_ids, "cli", owner.as_deref()).await?;
        duplicates_skipped = result.duplicates_skipped;
        console.success(format!(
            "Importação concluída: {} lote(s), {} novo(s), {} atualizado(s), {} duplicado(s) descartado(s).",
            result.batches_confirmed, result.inserted, result.updated, result.duplicates_skipped
        ));
        console.info(format!(
            "Transferências internas pareadas: {} fatura(s), {} Pix próprios, {} reservas marcadas, {} Pix titular marcados.",
            result.pairing.bill_pairs,
            result.pairing.pix_pairs,
            result.pairing.reserve_marked,
            result.pairing.owner_pix_marked,
        ));
        for warning in &result.warnings {
            console.warn(warning);
        }
    }

    let summaries = query::account_summaries().await?;
    if !summaries.is_empty() {
        console.table(
            ["Conta", "Lanç.", "Calculado", "Saldo arq.", "Diferença"],
            summaries.iter().map(|s| {
                let rep = s
                    .latest_check
                    .as_ref()
                    .map(|c| format!("R$ {}", c.reported_balance))
                    .unwrap_or_else(|| "—".into());
                let diff = s
                    .latest_check
                    .as_ref()
                    .map(|c| format!("R$ {}", c.difference))
                    .unwrap_or_else(|| "—".into());
                [
                    s.account_name.clone(),
                    s.total_count.to_string(),
                    format!("R$ {}", s.computed_balance),
                    rep,
                    diff,
                ]
            }),
        );
    }

    if let Some(report_path) = report {
        let md = query::generate_reconciliation_report(duplicates_skipped, &failed).await?;
        if let Some(parent) = report_path.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&report_path, md).await?;
        console.success(format!("Relatório de conferência gravado em {}", report_path.display()));
    }

    Ok(0)
}

/// Compara o dump local do `pluggy:dump` contra as movimentações importadas de arquivo
/// (por conta/cartão e mês) e gera relatório Markdown de conferência.
#[command("statements:reconcile-pluggy")]
pub async fn reconcile_pluggy(
    /// Caminho do arquivo JSON gerado pelo `pluggy:dump`. Se omitido, usa o mais recente em `.superpowers/sdd/fase-3/pluggy-dump/`.
    dump: Option<PathBuf>,
    /// Caminho do relatório Markdown de conferência.
    #[arg(long, default_value = ".superpowers/sdd/fase-3/conferencia-pluggy.md")]
    report: PathBuf,
    console: &mut Console,
) -> laravel::Result<u8> {
    let dump_path = match dump {
        Some(path) => path,
        None => match find_latest_pluggy_dump().await? {
            Some(path) => path,
            None => {
                console.error(
                    "Nenhum dump encontrado em .superpowers/sdd/fase-3/pluggy-dump/. Informe o caminho ou rode `pluggy:dump`.",
                );
                return Ok(1);
            }
        },
    };

    let raw = tokio::fs::read_to_string(&dump_path).await?;
    let snapshots: Vec<Snapshot> = serde_json::from_str(&raw)?;
    console.info(format!(
        "Conferindo {} item(ns) de {} contra os extratos importados...",
        snapshots.len(),
        dump_path.display()
    ));

    let (totals, md) = reconcile::reconcile_snapshots(&snapshots).await?;

    if let Some(parent) = report.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(&report, md).await?;

    console.table(
        [
            "Contas",
            "Conciliados",
            "Só arq.",
            "Só Pluggy (per.)",
            "Fora per.",
            "Pend.",
            "Parc. fut.",
            "Div. data",
            "Div. valor",
            "Div. sinal",
        ],
        [[
            totals.accounts_checked.to_string(),
            totals.matched_exact.to_string(),
            totals.only_in_file.to_string(),
            totals.only_in_pluggy.to_string(),
            (totals.out_of_period_before + totals.out_of_period_after).to_string(),
            totals.pending_in_pluggy.to_string(),
            totals.future_installments.to_string(),
            totals.date_divergences.to_string(),
            totals.amount_divergences.to_string(),
            totals.sign_divergences.to_string(),
        ]],
    );
    console.success(format!("Relatório gravado em {}", report.display()));

    Ok(0)
}

/// Sincroniza um dump offline do `pluggy:dump` para o banco local usando o mesmo pipeline
/// idempotente do sync online (contas, faturas, movimentações, saldo inicial e cofrinhos).
#[command("statements:sync-pluggy")]
pub async fn sync_pluggy_from_dump(
    /// Caminho do arquivo JSON gerado pelo `pluggy:dump`. Se omitido, usa o mais recente em `.superpowers/sdd/fase-3/pluggy-dump/`.
    dump: Option<PathBuf>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let dump_path = match dump {
        Some(path) => path,
        None => match find_latest_pluggy_dump().await? {
            Some(path) => path,
            None => {
                console.error(
                    "Nenhum dump encontrado em .superpowers/sdd/fase-3/pluggy-dump/. Informe o caminho ou rode `pluggy:dump`.",
                );
                return Ok(1);
            }
        },
    };

    let raw = tokio::fs::read_to_string(&dump_path).await?;
    let snapshots: Vec<Snapshot> = serde_json::from_str(&raw)?;
    console.info(format!(
        "Sincronizando {} item(ns) de {} para o banco local...",
        snapshots.len(),
        dump_path.display()
    ));

    let result = pluggy_sync::run_from_snapshots(&snapshots, "cli")
        .await
        .map_err(|err| laravel::Error::msg(err.to_string()))?;

    console.success(format!(
        "Sync concluído: {} conta(s), {} reserva(s), {} fatura(s), {} novo(s), {} atualizado(s), {} casado(s) com arquivo, {} vazamento(s) de cofrinho ignorado(s).",
        result.accounts_synced,
        result.reserve_accounts_synced,
        result.bills_synced,
        result.inserted,
        result.updated,
        result.matched_existing,
        result.skipped_reserve_leaks,
    ));

    let summaries = query::account_summaries().await?;
    if !summaries.is_empty() {
        console.table(
            ["Conta", "Lanç.", "Pend.", "Saldo exibido", "Saldo Pluggy", "Diferença"],
            summaries.iter().map(|s| {
                let rep = s
                    .latest_check
                    .as_ref()
                    .map(|c| format!("R$ {}", c.reported_balance))
                    .unwrap_or_else(|| "—".into());
                let diff = s
                    .latest_check
                    .as_ref()
                    .map(|c| format!("R$ {}", c.difference))
                    .unwrap_or_else(|| "—".into());
                [
                    s.account_name.clone(),
                    s.total_count.to_string(),
                    s.pending_count.to_string(),
                    format!("R$ {}", s.display_balance),
                    rep,
                    diff,
                ]
            }),
        );
    }

    Ok(0)
}

async fn find_latest_pluggy_dump() -> laravel::Result<Option<PathBuf>> {
    let dir = PathBuf::from(".superpowers/sdd/fase-3/pluggy-dump");
    let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
        return Ok(None);
    };
    let mut files = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files.pop())
}
