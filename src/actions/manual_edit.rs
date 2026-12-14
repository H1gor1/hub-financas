//! Regra "manual vence": todo campo editado à mão entra em `locked_fields`,
//! e a importação nunca sobrescreve um campo travado.

use laravel::db::Json;

/// Acrescenta `fields` à lista de campos travados, sem repetir e em ordem alfabética.
pub fn lock(locked: &Json<Vec<String>>, fields: &[&str]) -> Json<Vec<String>> {
    let mut all: Vec<String> = locked.0.clone();
    for field in fields {
        if !all.iter().any(|existing| existing == field) {
            all.push((*field).to_string());
        }
    }
    all.sort();
    Json(all)
}
