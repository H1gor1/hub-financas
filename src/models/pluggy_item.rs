use laravel::{model::model, time::Timestamp};

#[model]
pub struct PluggyItem {
    pub id: i64,
    pub item_id: String,
    pub institution: String,
    pub status: String,
    pub last_sync: Option<Timestamp>,
}
