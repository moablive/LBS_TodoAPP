//! Módulo de e-mail do TodoAPP: lê caixas IMAP, classifica e propõe tarefas (nunca cria sozinho).

pub mod crypto;
pub mod imap;
pub mod parse;
pub mod triage;
pub mod worker;
