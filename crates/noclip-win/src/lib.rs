pub mod abas;
pub mod agente;
pub mod atalho;
pub mod atualizar;
pub mod baixar;
pub mod captura;
pub mod chave;
pub mod claude;
pub mod codex;
pub mod entrada;
pub mod ganchos;
pub mod gemini;
pub mod ia;
pub mod imagem;
pub mod inicio;
pub mod inspecao;
pub mod instancia;
pub mod internet;
pub mod janelas;
pub mod mudanca;
pub mod processo;
pub mod programas;
pub mod roteador;
pub mod sistema;
pub mod trabalhador;
pub mod uia;
pub mod voz;

use windows::{
    Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    core::PCWSTR,
};

/// Exibe uma caixa de mensagem de erro nativa em português.
pub fn mostrar_erro(titulo: &str, mensagem: &str) {
    let titulo_w: Vec<u16> = titulo.encode_utf16().chain(std::iter::once(0)).collect();
    let msg_w: Vec<u16> = mensagem.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `titulo_w` e `msg_w` são buffers UTF-16 terminados em NUL válidos durante a chamada.
    let _ = unsafe {
        MessageBoxW(
            None,
            PCWSTR(msg_w.as_ptr()),
            PCWSTR(titulo_w.as_ptr()),
            MB_OK | MB_ICONERROR,
        )
    };
}
