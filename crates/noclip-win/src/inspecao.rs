use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindowDisplayAffinity,
            GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
            WDA_EXCLUDEFROMCAPTURE, WM_CLOSE, WM_HOTKEY, WM_LBUTTONDOWN, WM_LBUTTONUP,
            WM_RBUTTONUP, WS_EX_TRANSPARENT,
        },
    },
    core::{BOOL, Error},
};

use crate::instancia::NOME_MUTEX_INSTANCIA;

/// Valor esperado de `WDA_EXCLUDEFROMCAPTURE`.
pub const AFINIDADE_EXCLUIR_CAPTURA: u32 = WDA_EXCLUDEFROMCAPTURE.0;
/// Bit de `WS_EX_TRANSPARENT`.
pub const BIT_EX_TRANSPARENT: u32 = WS_EX_TRANSPARENT.0;

/// Verifica se o mutex de instância única já existe no sistema.
pub fn mutex_instancia_existe() -> bool {
    crate::instancia::existe(NOME_MUTEX_INSTANCIA)
}

/// Retorna o identificador bruto da janela atualmente em primeiro plano.
pub fn janela_em_primeiro_plano() -> usize {
    // SAFETY: leitura passiva do HWND em primeiro plano.
    unsafe { GetForegroundWindow() }.0 as usize
}

struct BuscaJanelas {
    classe_alvo: String,
    encontradas: Vec<(usize, u32)>,
}

extern "system" fn coletar_janelas(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut buf = [0u16; 128];
    // SAFETY: `buf` é um buffer válido na pilha com tamanho `buf.len()`.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if len == 0 {
        return BOOL(1);
    }
    let nome = String::from_utf16_lossy(&buf[..len]);
    // SAFETY: `lparam` aponta para `BuscaJanelas` vivo na pilha durante `EnumWindows`.
    let busca = unsafe { &mut *(lparam.0 as *mut BuscaJanelas) };
    if nome == busca.classe_alvo {
        let mut pid = 0u32;
        // SAFETY: `hwnd` foi fornecido por `EnumWindows` e `&mut pid` é válido.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        busca.encontradas.push((hwnd.0 as usize, pid));
    }
    BOOL(1)
}

/// Lista `(hwnd, pid)` de todas as janelas de topo com a classe informada.
pub fn listar_janelas_classe(classe: &str) -> Vec<(usize, u32)> {
    let mut busca = BuscaJanelas {
        classe_alvo: classe.to_string(),
        encontradas: Vec::new(),
    };
    let ptr = (&mut busca as *mut BuscaJanelas) as isize;
    // SAFETY: `coletar_janelas` tem ABI system e `ptr` aponta para `busca` válido durante `EnumWindows`.
    let _ = unsafe { EnumWindows(Some(coletar_janelas), LPARAM(ptr)) };
    busca.encontradas
}

/// Informa se a janela identificada por `hwnd` está visível.
pub fn janela_visivel(hwnd: usize) -> bool {
    // SAFETY: `IsWindowVisible` valida o handle internamente e é somente leitura.
    unsafe { IsWindowVisible(HWND(hwnd as *mut core::ffi::c_void)).as_bool() }
}

/// Lê os bits de `GWL_EXSTYLE` da janela informada.
pub fn estilo_estendido(hwnd: usize) -> u32 {
    // SAFETY: `GetWindowLongW` é somente leitura sobre o handle fornecido.
    let bits = unsafe { GetWindowLongW(HWND(hwnd as *mut core::ffi::c_void), GWL_EXSTYLE) };
    bits as u32
}

/// Lê a afinidade de captura (`GetWindowDisplayAffinity`) da janela informada.
pub fn afinidade_captura(hwnd: usize) -> Result<u32, Error> {
    let mut aff = 0u32;
    // SAFETY: `&mut aff` aponta para `u32` válido na pilha.
    unsafe { GetWindowDisplayAffinity(HWND(hwnd as *mut core::ffi::c_void), &mut aff) }?;
    Ok(aff)
}

/// Envia `WM_CLOSE` assincronamente à janela informada.
pub fn enviar_fechar(hwnd: usize) -> Result<(), Error> {
    // SAFETY: `PostMessageW` é assíncrono e seguro mesmo se a janela fechar concorrentemente.
    unsafe {
        PostMessageW(
            Some(HWND(hwnd as *mut core::ffi::c_void)),
            WM_CLOSE,
            WPARAM(0),
            LPARAM(0),
        )
    }
}

/// Envia `WM_HOTKEY` assincronamente à janela informada.
pub fn enviar_atalho(hwnd: usize, id: i32) -> Result<(), Error> {
    // SAFETY: `PostMessageW` é assíncrono e seguro para o identificador de atalho informado.
    unsafe {
        PostMessageW(
            Some(HWND(hwnd as *mut core::ffi::c_void)),
            WM_HOTKEY,
            WPARAM(id as usize),
            LPARAM(0),
        )
    }
}

/// Largura e altura atuais da janela informada, em pixels.
pub fn tamanho_janela(hwnd: usize) -> Result<(i32, i32), Error> {
    let mut rc = RECT::default();
    // SAFETY: `rc` é um ponteiro de saída válido; handle inválido só devolve erro.
    unsafe { GetWindowRect(HWND(hwnd as *mut core::ffi::c_void), &mut rc) }?;
    Ok((rc.right - rc.left, rc.bottom - rc.top))
}

/// Envia um clique do botão direito à janela informada, sem mexer no mouse.
pub fn enviar_botao_direito(hwnd: usize, x: i32, y: i32) -> Result<(), Error> {
    enviar_mouse(hwnd, WM_RBUTTONUP, 0, x, y)
}

/// Envia um clique do botão esquerdo à janela informada, sem mexer no mouse.
pub fn enviar_clique(hwnd: usize, x: i32, y: i32) -> Result<(), Error> {
    enviar_mouse(hwnd, WM_LBUTTONDOWN, 1, x, y)?;
    enviar_mouse(hwnd, WM_LBUTTONUP, 0, x, y)
}

fn enviar_mouse(hwnd: usize, msg: u32, botoes: usize, x: i32, y: i32) -> Result<(), Error> {
    let ponto = LPARAM((((y & 0xFFFF) << 16) | (x & 0xFFFF)) as isize);
    // SAFETY: `PostMessageW` é assíncrono e seguro mesmo se a janela fechar concorrentemente.
    unsafe {
        PostMessageW(
            Some(HWND(hwnd as *mut core::ffi::c_void)),
            msg,
            WPARAM(botoes),
            ponto,
        )
    }
}
