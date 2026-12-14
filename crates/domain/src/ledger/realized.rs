use rust_decimal::Decimal;

/// Resultado de uma venda: o que entrou líquido, quanto custou pelo preço médio e a diferença.
#[derive(Debug, Clone, PartialEq)]
pub struct RealizedGain {
    pub qty: Decimal,
    /// qty × preço − custos da venda.
    pub net_proceeds: Decimal,
    /// qty × preço médio no momento da venda.
    pub cost: Decimal,
    /// net_proceeds − cost (negativo = prejuízo).
    pub result: Decimal,
}
