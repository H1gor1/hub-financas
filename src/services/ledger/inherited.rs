//! Custo herdado nas "Transferência" da B3 (sem liquidação), que trazem quantidade e nenhum valor.
//!
//! Ex.: a fração de uma unit bonificada (KLBN11) é desmembrada em ações ON e PN (KLBN3, KLBN4):
//! uma saída e duas entradas no mesmo dia. A saída leva quantidade × preço médio (regra de sempre);
//! as entradas herdam esse custo, rateado pela quantidade. O grupo é conta + dia + raiz do código
//! (KLBN), o que também cobre a troca de custódia do mesmo ativo (sai e entra no mesmo dia).
//!
//! O custo de uma saída é calculado refazendo o livro do ativo de origem até ela, sem ler as
//! tabelas derivadas: o resultado não depende da ordem em que os recálculos rodam.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;

use laravel::time::civil::Date;
use rust_decimal::Decimal;

use super::{replay, required};
use crate::models::{Asset, Origin, Transaction, TransactionKind};

/// Custo total herdado por lançamento de entrada (ou o motivo de não ter custo).
pub(super) type Costs = HashMap<i64, Result<Decimal, String>>;

type CostsFuture<'a> = Pin<Box<dyn Future<Output = laravel::Result<Costs>> + Send + 'a>>;

/// Cada saída refaz o livro do ativo de origem; a cadeia não deveria passar de dois ou três níveis.
const MAX_DEPTH: usize = 16;

/// Entrada importada da B3 sem preço: espera o custo das saídas do mesmo grupo.
pub(super) fn waits_for_cost(entry: &Transaction) -> bool {
    entry.kind == TransactionKind::TransferIn && entry.unit_price.is_none() && is_b3_transfer(entry)
}

fn gives_cost(entry: &Transaction) -> bool {
    entry.kind == TransactionKind::TransferOut && is_b3_transfer(entry)
}

fn is_b3_transfer(entry: &Transaction) -> bool {
    entry.origin == Origin::ImportB3 && entry.transfer_group_id.is_none() && entry.deleted_at.is_none()
}

/// "KLBN11", "KLBN3" e "KLBN4" → "KLBN" (as 4 letras do emissor na B3).
fn root(symbol: &str) -> String {
    let symbol = symbol.trim().to_uppercase();
    match symbol.get(..4) {
        Some(prefix) if symbol.len() > 4 && prefix.chars().all(|c| c.is_ascii_alphabetic()) => prefix.to_string(),
        _ => symbol,
    }
}

/// Lançamentos do ativo na ordem do livro. No mesmo dia, as entradas que herdam custo vêm
/// depois de tudo: assim a saída que lhes dá o custo já foi aplicada.
pub(super) async fn entries_of(asset_id: i64) -> laravel::Result<Vec<Transaction>> {
    let mut entries = Transaction::query()
        .filter(Transaction::asset_id.eq(asset_id) & Transaction::deleted_at.is_null())
        .order_by(Transaction::trade_date)
        .order_by(Transaction::id)
        .get()
        .await?;
    entries.sort_by_key(|entry| (entry.trade_date, waits_for_cost(entry)));
    Ok(entries)
}

pub(super) fn costs(entries: &[Transaction], depth: usize) -> CostsFuture<'_> {
    Box::pin(async move {
        let mut costs = Costs::new();
        let mut symbols = Symbols::default();
        for entry in entries.iter().filter(|entry| waits_for_cost(entry)) {
            let Some(asset_id) = entry.asset_id else { continue };
            let root = root(&symbols.get(asset_id).await?);
            let (outs, ins) = group(entry.account_id, entry.trade_date, &root, &mut symbols).await?;
            let (outs, ins) = counterparts(entry, outs, ins);
            if outs.is_empty() {
                // Sem saída no grupo: vale a regra da transferência externa (informe o custo).
                continue;
            }
            let cost = if depth >= MAX_DEPTH {
                Err("cadeia de transferências longa demais para herdar o custo".to_string())
            } else {
                share(entry, &outs, &ins, depth).await?
            };
            costs.insert(entry.id, cost);
        }
        Ok(costs)
    })
}

/// Saídas que dão custo a esta entrada. Se o mesmo ativo saiu e entrou no dia (troca de custódia),
/// o custo fica com ele: TAEE11 e TAEE4 transferidos juntos não misturam preço médio. As demais
/// saídas (ex.: a fração da KLBN11) vão para as entradas de ativos que não saíram (KLBN3, KLBN4).
fn counterparts(
    entry: &Transaction,
    outs: Vec<Transaction>,
    ins: Vec<Transaction>,
) -> (Vec<Transaction>, Vec<Transaction>) {
    if outs.iter().any(|out| out.asset_id == entry.asset_id) {
        let same = |leg: &Transaction| leg.asset_id == entry.asset_id;
        return (
            outs.into_iter().filter(same).collect(),
            ins.into_iter().filter(same).collect(),
        );
    }
    let out_assets: HashSet<_> = outs.iter().map(|out| out.asset_id).collect();
    let in_assets: HashSet<_> = ins.iter().map(|leg| leg.asset_id).collect();
    (
        outs.into_iter()
            .filter(|out| !in_assets.contains(&out.asset_id))
            .collect(),
        ins.into_iter()
            .filter(|leg| !out_assets.contains(&leg.asset_id))
            .collect(),
    )
}

/// Parte do custo das saídas do grupo que cabe a esta entrada (proporcional à quantidade).
async fn share(
    entry: &Transaction,
    outs: &[Transaction],
    ins: &[Transaction],
    depth: usize,
) -> laravel::Result<Result<Decimal, String>> {
    let mut total = Decimal::ZERO;
    for out in outs {
        match removed_cost(out, depth + 1).await? {
            Ok(cost) => total += cost,
            Err(message) => return Ok(Err(message)),
        }
    }
    let qty = match required(entry.quantity.as_ref(), "quantidade") {
        Ok(qty) => qty,
        Err(message) => return Ok(Err(message)),
    };
    let mut in_qty = Decimal::ZERO;
    for leg in ins {
        match required(leg.quantity.as_ref(), "quantidade") {
            Ok(leg_qty) => in_qty += leg_qty,
            Err(message) => return Ok(Err(message)),
        }
    }
    if in_qty.is_zero() {
        return Ok(Err("quantidade não informada".to_string()));
    }
    Ok(Ok(total * qty / in_qty))
}

/// Quanto de custo a saída tirou do ativo de origem (quantidade × preço médio naquele momento).
async fn removed_cost(out: &Transaction, depth: usize) -> laravel::Result<Result<Decimal, String>> {
    let Some(asset_id) = out.asset_id else {
        return Ok(Err("saída sem ativo".to_string()));
    };
    let entries = entries_of(asset_id).await?;
    let Some(end) = entries.iter().position(|entry| entry.id == out.id) else {
        return Ok(Err(format!("saída #{} não encontrada", out.id)));
    };
    let prefix = &entries[..=end];
    let costs = costs(prefix, depth).await?;
    let replay = replay(prefix, &costs, Some(out.id));
    Ok(match (replay.removed_cost, replay.outcome.error) {
        (Some(cost), _) => Ok(cost),
        (None, Some(error)) => Err(format!("custo da saída de origem indisponível ({error})")),
        (None, None) => Err(format!("custo da saída #{} indisponível", out.id)),
    })
}

/// Saídas e entradas da B3 sem valor no mesmo dia, mesma conta e mesma raiz de código.
async fn group(
    account_id: i64,
    on: Date,
    root_code: &str,
    symbols: &mut Symbols,
) -> laravel::Result<(Vec<Transaction>, Vec<Transaction>)> {
    let legs = Transaction::query()
        .filter(
            Transaction::account_id.eq(account_id)
                & Transaction::trade_date.eq(on)
                & Transaction::deleted_at.is_null()
                & Transaction::transfer_group_id.is_null(),
        )
        .order_by(Transaction::id)
        .get()
        .await?;
    let (mut outs, mut ins) = (Vec::new(), Vec::new());
    for leg in legs {
        let Some(asset_id) = leg.asset_id else { continue };
        if root(&symbols.get(asset_id).await?) != root_code {
            continue;
        }
        if gives_cost(&leg) {
            outs.push(leg);
        } else if waits_for_cost(&leg) {
            ins.push(leg);
        }
    }
    Ok((outs, ins))
}

/// Ativos cujo custo herdado depende deste (em qualquer profundidade), sem repetir.
pub(super) async fn dependents(asset_id: i64) -> laravel::Result<Vec<i64>> {
    let mut symbols = Symbols::default();
    let mut seen = HashSet::from([asset_id]);
    let mut queue = VecDeque::from([asset_id]);
    let mut found = Vec::new();
    while let Some(current) = queue.pop_front() {
        let root_code = root(&symbols.get(current).await?);
        let outs = Transaction::query()
            .filter(
                Transaction::asset_id.eq(current)
                    & Transaction::kind.eq(TransactionKind::TransferOut)
                    & Transaction::deleted_at.is_null(),
            )
            .get()
            .await?;
        for out in outs.iter().filter(|out| gives_cost(out)) {
            let (_, ins) = group(out.account_id, out.trade_date, &root_code, &mut symbols).await?;
            for dependent in ins.iter().filter_map(|leg| leg.asset_id) {
                if seen.insert(dependent) {
                    found.push(dependent);
                    queue.push_back(dependent);
                }
            }
        }
    }
    Ok(found)
}

/// Código de cada ativo, lido uma vez por recálculo.
#[derive(Default)]
struct Symbols(HashMap<i64, String>);

impl Symbols {
    async fn get(&mut self, asset_id: i64) -> laravel::Result<String> {
        if let Some(symbol) = self.0.get(&asset_id) {
            return Ok(symbol.clone());
        }
        let symbol = Asset::find(asset_id)
            .await?
            .map(|asset| asset.symbol)
            .unwrap_or_default();
        self.0.insert(asset_id, symbol.clone());
        Ok(symbol)
    }
}
