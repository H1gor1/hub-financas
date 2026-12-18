use rust_decimal::Decimal;

/// Um evento que altera a posição de um ativo.
#[derive(Debug, Clone, PartialEq)]
pub enum LedgerEvent {
    Buy {
        qty: Decimal,
        unit_price: Decimal,
        fees: Decimal,
    },
    Sell {
        qty: Decimal,
        unit_price: Decimal,
        fees: Decimal,
    },
    /// Desdobramento: 1 ação vira `factor` ações (1:2 → factor 2).
    Split { factor: Decimal },
    /// Grupamento: 10 ações viram 1 → factor 0,1.
    ReverseSplit { factor: Decimal },
    /// Bonificação: `qty` ações novas a `unit_cost` cada (valor do fato relevante).
    Bonus { qty: Decimal, unit_cost: Decimal },
    /// Fixa a posição (saldo inicial ou ajuste manual de posição).
    SetPosition { qty: Decimal, avg_price: Decimal },
    /// Entrada por transferência externa (exige custo unitário de aquisição positivo).
    TransferIn { qty: Decimal, unit_cost: Option<Decimal> },
    /// Entrada que herda o custo de saídas do mesmo dia (fração da unit desmembrada em ON/PN,
    /// troca de custódia): `total_cost` é a parte do custo que saiu e pode ser zero.
    InheritedIn { qty: Decimal, total_cost: Decimal },
    /// Saída por transferência externa (retira quantidade ao PM atual do CPF, sem realizar lucro).
    TransferOut { qty: Decimal },
}
