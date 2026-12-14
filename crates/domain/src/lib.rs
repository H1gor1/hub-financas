//! Regras de negócio puras do Patrimônio.
//!
//! Nada aqui acessa banco, rede ou relógio: tudo é função de entrada → saída,
//! por isso os testes são simples e rápidos. O app Laravel for Rust só chama estas funções.

pub mod ledger;
