use std::time::{Duration, Instant};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WPARAM},
        System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE},
        UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW},
    },
    core::{Error, PCWSTR, w},
};

/// Nome do mutex de instância única (o instalador depende deste nome).
pub const NOME_MUTEX_INSTANCIA: PCWSTR = w!("Noclip_SingleInstance_Mutex");

const NOME_MSG_MOSTRAR: PCWSTR = w!("Noclip_MostrarCapsula");
const ESPERA_JANELA_MAX: Duration = Duration::from_secs(1);
const INTERVALO_TENTATIVA: Duration = Duration::from_millis(20);

/// Guarda do mutex de instância única; solta o handle automaticamente no `Drop`.
pub struct InstanciaUnica {
    handle: HANDLE,
}

impl Drop for InstanciaUnica {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            // SAFETY: `self.handle` foi criado por `CreateMutexW` e pertence exclusivamente a este struct.
            let _ = unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Resultado da tentativa de garantir instância única.
pub enum ResultadoInstancia {
    /// Esta é a primeira cópia; o mutex permanece ativo enquanto o valor existir.
    Primeira(InstanciaUnica),
    /// Já havia outra cópia em execução; ela foi avisada (se a janela apareceu em até 1 s).
    JaAberta,
}

pub(crate) fn existe(nome: PCWSTR) -> bool {
    // SAFETY: os chamadores fornecem nomes terminados em NUL válidos durante a chamada.
    let Ok(handle) = (unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, nome) }) else {
        return false;
    };
    drop(InstanciaUnica { handle });
    true
}

/// Registra (ou obtém) o identificador da mensagem usada para mostrar a cápsula já aberta.
pub fn mensagem_mostrar() -> Result<u32, Error> {
    // SAFETY: `NOME_MSG_MOSTRAR` é uma string estática terminada em NUL.
    let id = unsafe { RegisterWindowMessageW(NOME_MSG_MOSTRAR) };
    if id == 0 {
        return Err(Error::from_thread());
    }
    Ok(id)
}

/// Garante que apenas uma cópia do Noclip rode por vez.
///
/// Se outra cópia já detiver o mutex, tenta por até 1 s encontrar a janela de entrada
/// pela classe `classe_entrada` e enviar a mensagem registrada para mostrá-la.
pub fn garantir_instancia_unica(classe_entrada: PCWSTR) -> Result<ResultadoInstancia, Error> {
    if let Some(guarda) = tentar(NOME_MUTEX_INSTANCIA)? {
        return Ok(ResultadoInstancia::Primeira(guarda));
    }
    avisar_instancia_existente(classe_entrada);
    Ok(ResultadoInstancia::JaAberta)
}

fn tentar(nome: PCWSTR) -> Result<Option<InstanciaUnica>, Error> {
    // SAFETY: os chamadores fornecem nomes terminados em NUL válidos durante a chamada.
    let handle = unsafe { CreateMutexW(None, false, nome) }?;
    // SAFETY: lê o erro da thread imediatamente após CreateMutexW.
    let existe = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    Ok((!existe).then_some(InstanciaUnica { handle }))
}

/// Espera a outra cópia sair, sem avisá-la nem mostrá-la. `None` se ela não saiu.
pub fn esperar_vez(prazo: Duration) -> Result<Option<InstanciaUnica>, Error> {
    esperar(NOME_MUTEX_INSTANCIA, prazo)
}

fn esperar(nome: PCWSTR, prazo: Duration) -> Result<Option<InstanciaUnica>, Error> {
    let inicio = Instant::now();
    loop {
        if let Some(guarda) = tentar(nome)? {
            return Ok(Some(guarda));
        }
        let restante = prazo.saturating_sub(inicio.elapsed());
        if restante.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(INTERVALO_TENTATIVA.min(restante));
    }
}

#[test]
fn espera_sem_avisar() {
    let nome = windows::core::HSTRING::from(format!("NoclipTesteMutex-{}", std::process::id()));
    let nome = PCWSTR(nome.as_ptr());
    assert!(!existe(nome));
    let guarda = tentar(nome).unwrap().unwrap();
    assert!(existe(nome));
    let inicio = Instant::now();
    assert!(esperar(nome, INTERVALO_TENTATIVA).unwrap().is_none());
    assert!(inicio.elapsed() >= INTERVALO_TENTATIVA);
    drop(guarda);
    assert!(esperar(nome, Duration::ZERO).unwrap().is_some());
}

fn avisar_instancia_existente(classe_entrada: PCWSTR) {
    let Ok(msg) = mensagem_mostrar() else {
        return;
    };

    let limite = Instant::now() + ESPERA_JANELA_MAX;
    loop {
        // SAFETY: `classe_entrada` é uma string válida terminada em NUL.
        if let Ok(hwnd) = unsafe { FindWindowW(classe_entrada, PCWSTR::null()) }
            && !hwnd.0.is_null()
        {
            // SAFETY: `hwnd` foi retornado por `FindWindowW` e `PostMessageW` é assíncrono e seguro
            // mesmo se a janela fechar concorrentemente.
            let _ = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0)) };
            return;
        }

        let agora = Instant::now();
        if agora >= limite {
            return;
        }
        let restante = limite.saturating_duration_since(agora);
        std::thread::sleep(INTERVALO_TENTATIVA.min(restante));
    }
}
