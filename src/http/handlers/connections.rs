use crate::{
    config::services::Pluggy,
    models::{JobRun, PluggyItem},
    services::pluggy::{self, matching::is_aggregator_name},
};
use laravel::{
    config::Section,
    db,
    inertia::{self, Page, props},
    prelude::*,
    validation::{Valid, invalid},
};
use providers::ProviderError;

pub async fn index(config: Section<Pluggy>) -> laravel::Result<Page> {
    let connections = PluggyItem::query()
        .order_by(PluggyItem::institution)
        .order_by(PluggyItem::id)
        .get()
        .await?;
    let last_sync_job = JobRun::query()
        .filter(JobRun::job.eq("sync_pluggy"))
        .order_by(JobRun::id.desc())
        .first()
        .await?;
    Ok(inertia::render(
        "Connections/Index",
        props! { connections, configured => config.is_configured(), last_sync_job },
    ))
}

#[laravel::input]
#[validate(anyone)]
pub struct Connection {
    #[validate(required, uuid)]
    item_id: String,
}

pub async fn store(config: Section<Pluggy>, Valid(input): Valid<Connection>) -> laravel::Result<Redirect> {
    let mut client = pluggy::client(&config).ok_or_else(|| laravel::abort(503))?;
    let item = match client.item(&input.item_id).await {
        Ok(item) => item,
        Err(ProviderError::NotFound) => invalid!(item_id => "Item não encontrado nesta aplicação Pluggy."),
        Err(_) => {
            invalid!(item_id => "Não foi possível consultar a Pluggy. Verifique as credenciais ou tente novamente.")
        }
    };
    let id = item.id;
    let institution = item.connector.map(|c| c.name).unwrap_or_else(|| "Instituição".into());
    // "Meu Pluggy" não diz qual é o banco; a sincronização descobre e não deve ser desfeita aqui.
    let aggregator = is_aggregator_name(&institution);
    let status = item.status;
    let sync = item.last_updated_at;
    db::query!(
        "INSERT INTO pluggy_items (item_id,institution,status,last_sync)
                VALUES ({id},{institution},{status},{sync})
                ON CONFLICT (item_id) DO UPDATE SET
                institution=CASE WHEN {aggregator} THEN pluggy_items.institution ELSE EXCLUDED.institution END,
                status=EXCLUDED.status,last_sync=EXCLUDED.last_sync"
    )
    .statement()
    .await?;
    Ok(Redirect::to("/connections"))
}

pub mod tokens {
    use super::*;
    use serde_json::json;

    #[laravel::input]
    #[validate(anyone)]
    pub struct Token {
        #[validate(uuid, exists(PluggyItem::item_id))]
        item_id: Option<String>,
    }

    pub async fn store(config: Section<Pluggy>, Valid(input): Valid<Token>) -> laravel::Result<Response> {
        let mut client = pluggy::client(&config).ok_or_else(|| laravel::abort(503))?;
        let ids = client.connector_ids().await.map_err(|_| laravel::abort(502))?;
        let token = client
            .connect_token(input.item_id.as_deref(), config.oauth_return())
            .await
            .map_err(|_| laravel::abort(502))?;
        Ok(Json(json!({"token":token,"connectorIds":ids})).with_header("cache-control", "no-store"))
    }
}
