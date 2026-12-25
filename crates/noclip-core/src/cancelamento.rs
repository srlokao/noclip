//! Sinal de cancelamento da tarefa, visto por todas as esperas: tela, IA, internet e motor.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

/// Erro indicando que a espera foi interrompida por cancelamento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelado;

/// Quem espera em outra variável de condição e precisa acordar com o cancelamento.
pub trait Acordar: Send + Sync {
    fn acordar(&self);
}

#[derive(Default)]
struct Sinal {
    ativo: Mutex<bool>,
    cv: Condvar,
    outros: Mutex<Vec<Weak<dyn Acordar>>>,
}

/// Sinal de cancelamento que acorda esperas (`esperar_mudanca` ou `esperar`) imediatamente,
/// sem consulta periódica.
#[derive(Clone, Default)]
pub struct Cancelamento(Arc<Sinal>);

impl Cancelamento {
    pub fn novo() -> Self {
        Self::default()
    }

    pub fn cancelar(&self) {
        *travar(&self.0.ativo) = true;
        self.0.cv.notify_all();
        let outros: Vec<_> = travar(&self.0.outros)
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        for outro in outros {
            outro.acordar();
        }
    }

    pub fn cancelado(&self) -> bool {
        *travar(&self.0.ativo)
    }

    /// Espera até `prazo` ou até ser cancelado. Retorna `false` se cancelado, `true` se o prazo venceu.
    pub fn esperar(&self, prazo: Duration) -> bool {
        let ativo = travar(&self.0.ativo);
        let (ativo, _) = self
            .0
            .cv
            .wait_timeout_while(ativo, prazo, |ativo| !*ativo)
            .unwrap_or_else(PoisonError::into_inner);
        !*ativo
    }

    /// Quem espera em outra variável de condição passa a ser acordado também.
    pub fn registrar<T: Acordar + 'static>(&self, quem: &Arc<T>) {
        let novo: Weak<dyn Acordar> = Arc::downgrade(quem) as _;
        let mut outros = travar(&self.0.outros);
        outros.retain(|w| w.strong_count() > 0);
        if !outros.iter().any(|w| w.ptr_eq(&novo)) {
            outros.push(novo);
        }
    }
}

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
