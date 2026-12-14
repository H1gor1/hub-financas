# Decisões

Registro curto de decisões de detalhe (as grandes estão em `docs/superpowers/specs/`).

| Data | Decisão | Por quê |
|---|---|---|
| 14/12/2026 | Identificadores de código e enums do banco em inglês (`buy`, `sell`…); interface em pt-BR. | Padrão do ecossistema Rust/Laravel; tradução fica só na camada de apresentação. |
| 14/12/2026 | Regras de negócio em crates puros (`crates/domain`, `crates/importers`), sem banco nem rede. | Testes rápidos e o app Laravel for Rust fica só como orquestração (como Actions/Services no Laravel PHP). |
| 14/12/2026 | `Position` guarda custo total, não preço médio. | O PM é sempre `custo / qtd`; evita acumular arredondamento a cada evento. |
| 14/12/2026 | Hash de importação = chave (data, tipo, produto, entrada/saída, nº da ocorrência) + conteúdo (qtd, preço, valor). | Distingue linha duplicada, alterada e duas operações idênticas legítimas no mesmo dia. |
| 14/12/2026 | Abas desconhecidas da Posição B3 são listadas em `ignored_sheets`. | Nada é descartado em silêncio. |
| 14/12/2026 | Fixtures de teste geradas em código (`rust_xlsxwriter`), nenhum .xlsx no repo. | Repo público; planilhas reais estão no `.gitignore`. |
