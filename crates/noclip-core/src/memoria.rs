//! Conversa da conexão atual. Ao desconectar, basta descartar a memória.
use crate::motor::continues;
use std::{collections::VecDeque, time::Duration};

const VOZ: &str = "(pedido por voz)";
const RECENTE: Duration = Duration::from_secs(1800);

/// Pergunta ainda sem resposta, com o pedido que a originou.
pub(crate) struct PendingAsk {
    pub ts: Duration,
    pub task: String,
    pub question: String,
    pub history: Vec<String>,
}

/// Guarda no máximo seis trocas. Não implementa Debug porque contém falas da pessoa.
#[derive(Default)]
pub struct Memoria {
    turns: VecDeque<(Duration, String, String)>,
    pub(crate) pending_ask: Option<PendingAsk>,
}
impl Memoria {
    pub fn remember_turn(&mut self, now: Duration, task: &str, result: &str, voice: bool) {
        if self.turns.len() == 6 {
            self.turns.pop_front();
        }
        self.turns
            .push_back((now, if voice { VOZ } else { task }.into(), result.into()));
    }
    pub fn last_request(&self, now: Duration) -> Option<&str> {
        self.turns
            .iter()
            .rev()
            .take_while(|(ts, t, _)| now.saturating_sub(*ts) <= RECENTE && t != VOZ)
            .find(|(_, t, _)| !continues(t))
            .map(|(_, t, _)| t.as_str())
            .filter(|t| !t.is_empty())
    }
    pub fn conversation(&self, now: Duration) -> Vec<String> {
        self.turns
            .iter()
            .filter(|(ts, _, _)| now.saturating_sub(*ts) <= RECENTE)
            .map(|(_, t, r)| {
                format!(
                    "Usuário: {} | Noclip: {}",
                    t.chars().take(300).collect::<String>(),
                    r.chars().take(200).collect::<String>()
                )
            })
            .collect()
    }
    pub(crate) fn take_ask(&mut self, now: Duration) -> Option<PendingAsk> {
        self.pending_ask
            .take()
            .filter(|a| now.saturating_sub(a.ts) <= Duration::from_secs(300))
    }
}
