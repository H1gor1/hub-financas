use crate::{config::services::Pluggy, models::PluggyItem, services::pluggy};
use laravel::{
    config::Section,
    console::{Console, command},
};
use providers::ProviderError;
use std::{
    collections::BTreeSet,
    fs::{DirBuilder, OpenOptions},
    io::{BufWriter, Error, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
};

/// Coleta os dados da Pluggy para conferência local.
#[command("pluggy:dump")]
pub async fn dump(config: Section<Pluggy>, console: &mut Console) -> laravel::Result<()> {
    let mut client =
        pluggy::client(&config).ok_or_else(|| Error::other("Configure PLUGGY_CLIENT_ID e PLUGGY_CLIENT_SECRET"))?;
    let mut ids: BTreeSet<_> = PluggyItem::query()
        .get()
        .await?
        .into_iter()
        .map(|item| item.item_id)
        .collect();
    match client.items().await {
        Ok(items) => ids.extend(items.into_iter().map(|i| i.id)),
        Err(ProviderError::Http(403)) => {
            console.info("Listagem restrita. Usando somente os itens cadastrados em Conexões.")
        }
        Err(error) => return Err(error.into()),
    }
    if ids.is_empty() {
        return Err(Error::other("Cadastre um item em Conexões antes de coletar.").into());
    }
    let mut snapshots = Vec::new();
    for id in ids {
        snapshots.push(client.snapshot(&id).await?);
    }
    let dir = Path::new(".superpowers/sdd/fase-3/pluggy-dump");
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let path = dir.join(format!("pluggy-{}.json", laravel::now().timestamp().as_millisecond()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    let mut output = BufWriter::new(file);
    serde_json::to_writer_pretty(&mut output, &snapshots)?;
    output.flush()?;
    console.success(format!("{} item(ns) em {}", snapshots.len(), path.display()));
    Ok(())
}
