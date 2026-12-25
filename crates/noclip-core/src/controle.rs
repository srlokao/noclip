//! Cancelar, pausar, corrigir e responder: o que chega de fora enquanto o motor trabalha.

use crate::{cancelamento::Cancelamento, contrato::DiagError, voz::Wav};
use std::sync::{Arc, Mutex, MutexGuard};

/// Como a pessoa assumiu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Mouse,
    Click,
    Key,
}

#[derive(Default)]
struct Estado {
    cancel: Cancelamento,
    motivo: Option<String>,
    paused: bool,
    auto: bool,
    /// Falta avisar na tela que a pessoa assumiu.
    aviso: Option<Input>,
    armed: bool,
    revision: u64,
    reobserve: bool,
    queue: Vec<(String, Option<Wav>)>,
    serial: u64,
    /// O cartão aberto e a resposta dele.
    card: Option<(u64, Option<bool>)>,
}

/// O que a interface e a vigia mandam no meio de uma tarefa. Clonar dá outra ponta do mesmo
/// controle. Nada é chamado com a trava presa.
#[derive(Default, Clone)]
pub struct Controle(Arc<Mutex<Estado>>);
impl Controle {
    fn lock(&self) -> MutexGuard<'_, Estado> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Esquece a tarefa anterior. O número dos cartões continua, para uma resposta velha não servir.
    pub fn begin_task(&self) -> Cancelamento {
        let mut e = self.lock();
        *e = Estado {
            serial: e.serial,
            armed: true,
            ..Default::default()
        };
        e.cancel.clone()
    }

    /// Um controle novo, já valendo, para a próxima tarefa. A anterior segue cancelada no dela, e
    /// o número dos cartões continua.
    pub fn next_task(&self) -> (Self, Cancelamento) {
        let novo = Self::default();
        novo.lock().serial = self.lock().serial;
        let cancel = novo.begin_task();
        (novo, cancel)
    }

    pub fn cancel(&self, motivo: impl Into<String>) {
        let motivo = motivo.into();
        let token = {
            let mut e = self.lock();
            e.motivo.get_or_insert(motivo);
            e.cancel.clone()
        };
        token.cancelar()
    }

    pub fn esc(&self) {
        self.cancel("Interrompido com Esc.")
    }

    pub fn reason(&self) -> Option<String> {
        self.lock().motivo.clone()
    }

    pub fn paused(&self) -> bool {
        self.lock().paused
    }

    pub fn revision(&self) -> u64 {
        self.lock().revision
    }

    pub fn needs_reobserve(&self) -> bool {
        self.lock().reobserve
    }

    pub fn take_reobserve(&self) -> bool {
        std::mem::take(&mut self.lock().reobserve)
    }

    pub fn pause(&self) {
        let mut e = self.lock();
        e.paused = true;
        e.auto = false;
        e.reobserve = true;
    }

    pub fn resume(&self) {
        let mut e = self.lock();
        e.paused = false;
        e.aviso = None;
        e.auto = false;
        e.reobserve = true;
    }

    pub fn steer(&self, text: impl Into<String>, audio: Option<Wav>) {
        let text = text.into();
        let mut e = self.lock();
        e.queue.push((text.trim().into(), audio));
        e.revision += 1;
        e.reobserve = true;
        e.paused = false;
        e.aviso = None;
        e.auto = false;
    }

    /// As correções que chegaram, juntas, com o áudio da última.
    pub fn consume_steering(&self) -> (String, Option<Wav>) {
        let q = {
            let mut e = self.lock();
            if !e.queue.is_empty() {
                e.reobserve = false
            }
            std::mem::take(&mut e.queue)
        };
        let mut audio = None;
        let mut texts = vec![];
        for (t, a) in q {
            if !t.is_empty() {
                texts.push(t)
            }
            if a.is_some() {
                audio = a
            }
        }
        (texts.join(" | "), audio)
    }

    pub fn arm(&self, on: bool) {
        self.lock().armed = on
    }

    /// Só mexer o mouse retoma sozinho; clicar ou digitar espera `resume`.
    pub fn user_took_over(&self, input: Input) {
        let mut e = self.lock();
        if !e.armed || (e.paused && (!e.auto || input == Input::Mouse)) {
            return;
        }
        e.paused = true;
        e.auto = input == Input::Mouse;
        e.aviso = Some(input);
        e.reobserve = true;
    }
    pub(crate) fn aviso(&self) -> Option<Input> {
        self.lock().aviso.take()
    }
    pub(crate) fn auto_resume(&self) -> bool {
        let mut e = self.lock();
        if !e.auto {
            return false;
        }
        e.auto = false;
        e.paused = false;
        true
    }
    pub(crate) fn card(&self) -> u64 {
        let mut e = self.lock();
        e.serial += 1;
        e.card = Some((e.serial, None));
        e.serial
    }

    pub fn answer(&self, id: u64, ok: bool) {
        let mut e = self.lock();
        if e.card == Some((id, None)) {
            e.card = Some((id, Some(ok)))
        }
    }

    pub fn response(&self, id: u64) -> Option<bool> {
        let mut e = self.lock();
        if let Some((i, Some(ok))) = e.card
            && i == id
        {
            e.card = None;
            return Some(ok);
        }
        None
    }
    pub(crate) fn dismiss(&self) {
        self.lock().card = None
    }
    pub(crate) fn check(&self) -> Result<(), DiagError> {
        if let Some(m) = self.reason() {
            return Err(DiagError::new("NOCLIP-E01", "cancel", m));
        }
        Ok(())
    }

    /// `Err` se cancelou, pausou ou chegou correção desde `revision`.
    pub(crate) fn guard(&self, revision: u64) -> Result<(), DiagError> {
        let e = self.lock();
        if let Some(m) = &e.motivo {
            return Err(DiagError::new("NOCLIP-E01", "cancel", m));
        }
        if e.paused || e.reobserve || revision != e.revision {
            return Err(DiagError::new(
                "NOCLIP-E05",
                "interrupted",
                "O pedido foi interrompido.",
            ));
        }
        Ok(())
    }
}
