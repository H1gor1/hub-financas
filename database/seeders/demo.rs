//! Dados fictícios para desenvolvimento e demonstração (nenhum dado real).
//! Pode rodar várias vezes: cada registro é procurado antes de ser criado.

use laravel::db::{self, seeder};
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::time::civil;

use crate::audit;
use crate::models::{
    Account, AccountKind, Asset, AssetClass, Institution, InstitutionKind, Origin, PriceSource, Transaction,
    TransactionKind,
};

#[seeder]
pub async fn demo() -> laravel::Result<()> {
    db::transaction(async |tx| {
        audit::set_actor(tx, "seeder", Origin::System).await?;

        let broker = Institution::first_or_create(
            Institution::name.eq("Corretora Exemplo"),
            create!(Institution {
                kind: InstitutionKind::BrBroker,
                ..
            }),
        )
        .await?;

        let account = Account::first_or_create(
            Account::institution_id.eq(broker.id) & Account::name.eq("Conta investimentos"),
            create!(Account {
                kind: AccountKind::Brokerage,
                ..
            }),
        )
        .await?;

        let stock = Asset::first_or_create(
            Asset::symbol.eq("EXMP3"),
            create!(Asset {
                name: "Empresa Exemplo ON",
                class: AssetClass::Stock,
                price_source: PriceSource::Manual,
                ..
            }),
        )
        .await?;

        let buys = [
            ("demo-1", "2026-01-05", "100", "10.00"),
            ("demo-2", "2026-02-02", "50", "12.00"),
        ];
        for (key, date, quantity, price) in buys {
            let trade_date: civil::Date = date.parse()?;
            let quantity: Decimal = quantity.parse()?;
            let unit_price: Decimal = price.parse()?;

            Transaction::first_or_create(
                Transaction::import_key_hash.eq(key),
                create!(Transaction {
                    account_id: account.id,
                    asset_id: stock.id,
                    kind: TransactionKind::Buy,
                    trade_date,
                    quantity,
                    unit_price,
                    origin: Origin::System,
                    ..
                }),
            )
            .await?;
        }

        Ok(())
    })
    .await
}
