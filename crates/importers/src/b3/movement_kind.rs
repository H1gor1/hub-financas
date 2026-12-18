use crate::normalize::fold;

/// Tipo de movimentação da B3 que o sistema sabe tratar. O resto vira `Unknown`
/// e vai para a fila de revisão manual (nunca é descartado).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MovementKind {
    /// "Transferência - Liquidação": compra (Credito) ou venda (Debito) liquidada.
    Settlement,
    Dividend,
    /// Juros sobre capital próprio.
    Jcp,
    /// "Rendimento" (FIIs).
    FiiIncome,
    /// "Desdobro".
    Split,
    ReverseSplit,
    /// "Bonificação em Ativos".
    Bonus,
    /// "Transferência" (sem liquidação): só quantidade, sem dinheiro. Ex.: fração da unit
    /// desmembrada em ações ON/PN, troca de custódia.
    Transfer,
    /// "Fração em Ativos": a fração vai para o leilão.
    FractionToAuction,
    /// "Leilão de Fração": a fração foi vendida no leilão.
    FractionAuction,
    Unknown(String),
}

impl MovementKind {
    pub fn from_b3(text: &str) -> Self {
        match fold(text).as_str() {
            "transferencia - liquidacao" => Self::Settlement,
            "dividendo" => Self::Dividend,
            "juros sobre capital proprio" => Self::Jcp,
            "rendimento" => Self::FiiIncome,
            "desdobro" => Self::Split,
            "grupamento" => Self::ReverseSplit,
            "bonificacao em ativos" => Self::Bonus,
            "transferencia" => Self::Transfer,
            "fracao em ativos" => Self::FractionToAuction,
            "leilao de fracao" => Self::FractionAuction,
            _ => Self::Unknown(text.trim().to_string()),
        }
    }
}
