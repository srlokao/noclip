//! Ajustes do processo e da thread do motor que dependem direto do Windows.

use std::sync::Once;

use noclip_core::contrato::DiagError;
use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoIncrementMTAUsage, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};

use crate::entrada;

/// Garante o MTA do processo e da thread do motor. Deve ser o último campo a cair.
pub struct ComMtaGuard {
    owned: bool,
}

impl ComMtaGuard {
    pub fn iniciar() -> Result<Self, DiagError> {
        static MANTER_LIGADO: Once = Once::new();
        MANTER_LIGADO.call_once(|| {
            // SAFETY: sem pré-condições; o registro fica ativo até o processo encerrar (decisão COM).
            let _ = unsafe { CoIncrementMTAUsage() };
        });
        // SAFETY: inicializa COM em MTA nesta thread; o `Drop` desfaz se `owned` for verdadeiro.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let owned = hr == S_OK || hr == S_FALSE;
        if !owned && hr != RPC_E_CHANGED_MODE {
            return Err(DiagError::new(
                "NOCLIP-E01",
                "desktop",
                "Não foi possível preparar o COM da thread do motor.",
            ));
        }
        Ok(Self { owned })
    }
}

impl Drop for ComMtaGuard {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: corresponde ao `CoInitializeEx` bem-sucedido nesta mesma thread; todos os
            // objetos COM de `RecursosTela` já foram liberados antes deste campo.
            unsafe { CoUninitialize() };
        }
    }
}

/// Data e hora do relógio da pessoa, como `24/12/2026 15:04`.
pub fn data_e_hora() -> String {
    // SAFETY: sem pré-condições; devolve a estrutura por valor.
    let t = unsafe { GetLocalTime() };
    format!(
        "{:02}/{:02}/{} {:02}:{:02}",
        t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute
    )
}

/// `true` com a tecla Esc apertada agora.
pub fn esc_pressionado() -> bool {
    // SAFETY: `GetAsyncKeyState` é somente leitura e não tem pré-condições.
    let estado = unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) };
    (estado as u16 & 0x8000) != 0
}

/// Impede (ou volta a permitir) que a tela apague e o PC durma enquanto esta thread trabalha.
pub fn manter_acordado(ativo: bool) {
    let flags = if ativo {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: `SetThreadExecutionState` atua apenas no estado de energia desta thread.
    let _ = unsafe { SetThreadExecutionState(flags) };
}

/// Fecha o processo na hora, sem esperar threads presas em outro programa. Os programas da IA caem
/// junto: vivem num grupo que morre com o Noclip.
pub fn encerrar_na_marra(codigo: u32) -> ! {
    entrada::soltar_presas();
    // SAFETY: o identificador do próprio processo é sempre válido.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), codigo) };
    std::process::abort()
}
