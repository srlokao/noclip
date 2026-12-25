//! Janela nativa de diagnóstico (`Noclip · Diagnóstico`) com controles do Windows (`STATIC` e `BUTTON`).

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
};

use noclip_core::diagnostico::{Secao, texto};
use windows::{
    Win32::{
        Foundation::{
            COLORREF, GlobalFree, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
        },
        Graphics::{
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::{
                CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontIndirectW, CreateSolidBrush,
                DEFAULT_CHARSET, DEFAULT_PITCH, DT_CALCRECT, DT_CENTER, DT_EDITCONTROL, DT_LEFT,
                DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteObject, DrawTextW,
                FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, FillRect, GetDC, GetMonitorInfoW, HBRUSH, HDC,
                HFONT, LOGFONTW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
                OUT_DEFAULT_PRECIS, ReleaseDC, SelectObject, SetBkColor, SetBkMode, SetTextColor,
                TRANSPARENT,
            },
        },
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            LibraryLoader::GetModuleHandleW,
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
        UI::{
            Controls::{DRAWITEMSTRUCT, ODS_SELECTED, SetScrollInfo, SetWindowTheme},
            HiDpi::{
                AdjustWindowRectExForDpi, GetDpiForMonitor, GetSystemMetricsForDpi,
                MDT_EFFECTIVE_DPI,
            },
            Input::KeyboardAndMouse::{
                GetKeyState, SetFocus, VK_C, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
                VK_NEXT, VK_PRIOR, VK_UP,
            },
            WindowsAndMessaging::{
                BN_CLICKED, BS_OWNERDRAW, BeginDeferWindowPos, CallWindowProcW, CreateWindowExW,
                DefWindowProcW, DeferWindowPos, DestroyWindow, EndDeferWindowPos, GWLP_ID,
                GWLP_USERDATA, GWLP_WNDPROC, GetClientRect, GetWindowLongPtrW, GetWindowRect,
                GetWindowTextW, HMENU, HWND_TOPMOST, IDC_ARROW, IsWindow, LoadCursorW,
                RegisterClassW, SB_BOTTOM, SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP,
                SB_THUMBPOSITION, SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLINFO, SIF_ALL, SIF_POS,
                SM_CXVSCROLL, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
                SendMessageW, SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongPtrW,
                SetWindowPos, SetWindowTextW, ShowWindow, UnregisterClassW, WDA_EXCLUDEFROMCAPTURE,
                WDA_NONE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC,
                WM_DESTROY, WM_DPICHANGED, WM_DRAWITEM, WM_ERASEBKGND, WM_KEYDOWN, WM_MOUSEWHEEL,
                WM_NCDESTROY, WM_SETFONT, WM_VSCROLL, WNDCLASSW, WS_CAPTION, WS_CHILD,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
                WS_VSCROLL,
            },
        },
    },
    core::{BOOL, Error, HSTRING, PCWSTR, w},
};

use crate::janela::{AreaUtil, RetanguloPx, escalar_px};

/// Classe da janela nativa de diagnóstico.
pub const CLASSE_DIAGNOSTICO: PCWSTR = w!("Noclip_Diagnostico");
/// Nome textual da classe da janela de diagnóstico.
pub const NOME_CLASSE_DIAGNOSTICO: &str = "Noclip_Diagnostico";

const DPI_BASE: u32 = 96;

/// As cores da ilha: preto, branco, cinza e o magenta da marca.
const COR_FUNDO: COLORREF = COLORREF(0);
const COR_TEXTO: COLORREF = COLORREF(0xFF | (0xFF << 8) | (0xFF << 16));
const COR_MUTED: COLORREF = COLORREF(0xA1 | (0xA1 << 8) | (0xAA << 16));
const COR_TITULO: COLORREF = COLORREF(0xFF | (0x1F << 8) | (0xD8 << 16));
const COR_BOTAO: COLORREF = COLORREF(0x2A | (0x2A << 8) | (0x30 << 16));
const COR_BOTAO_APERTADO: COLORREF = COLORREF(0x1B | (0x1B << 8) | (0x1F << 16));

const FECHAR: &str = "Fechar";
const COPIAR: &str = "Copiar";
const COPIADO: &str = "Copiado";

const ID_BOTAO_COPIAR: isize = 5;
const ID_BOTAO_FECHAR: isize = 1;
const ID_TITULO: isize = 2;
const ID_CHAVE: isize = 3;
const ID_VALOR: isize = 4;

const ESTILO_BASE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0);
const ESTILO_EX: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0);

#[derive(Debug, Clone, Copy)]
struct ControleFilho {
    hwnd: HWND,
    x: i32,
    y: i32,
    largura: i32,
    altura: i32,
}

struct EstadoDiag {
    hwnd: Cell<Option<HWND>>,
    botao_copiar: Cell<Option<HWND>>,
    botao_fechar: Cell<Option<HWND>>,
    /// O dos dois botões: eles são da mesma classe do Windows.
    botao_proc_original: Cell<isize>,
    /// Os testes trocam para não mexer na área de transferência da pessoa.
    copiar_texto: Cell<fn(HWND, &str) -> bool>,
    pincel_fundo: Cell<HBRUSH>,
    fonte_texto: Cell<HFONT>,
    fonte_titulo: Cell<HFONT>,
    dpi: Cell<u32>,
    dpi_forcado: Cell<Option<u32>>,
    excluir_captura: Cell<bool>,
    ativar: Cell<bool>,
    secoes: RefCell<Vec<Secao>>,
    controles: RefCell<Vec<ControleFilho>>,
    altura_conteudo: Cell<i32>,
    altura_visivel: Cell<i32>,
    rolagem: Cell<i32>,
}

impl EstadoDiag {
    fn max_rolagem(&self) -> i32 {
        (self.altura_conteudo.get() - self.altura_visivel.get()).max(0)
    }

    fn rolar_para(&self, destino: i32) {
        let Some(hwnd) = self.hwnd.get() else {
            return;
        };
        let novo = destino.clamp(0, self.max_rolagem());
        if novo == self.rolagem.get() {
            return;
        }
        self.rolagem.set(novo);
        self.reposicionar_controles(novo);
        let si = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_POS,
            nPos: novo,
            ..Default::default()
        };
        // SAFETY: `hwnd` pertence a esta thread e `si.cbSize` está preenchido corretamente.
        unsafe {
            SetScrollInfo(hwnd, SB_VERT, &si, true);
        }
    }

    fn reposicionar_controles(&self, rolagem: i32) {
        let controles = self.controles.borrow();
        if controles.is_empty() {
            return;
        }
        // SAFETY: todos os controles filhos pertencem à janela desta thread.
        unsafe {
            if let Ok(mut hdwp) = BeginDeferWindowPos(controles.len() as i32) {
                for c in controles.iter() {
                    if let Ok(next) = DeferWindowPos(
                        hdwp,
                        c.hwnd,
                        None,
                        c.x,
                        c.y - rolagem,
                        c.largura,
                        c.altura,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
                    ) {
                        hdwp = next;
                    }
                }
                let _ = EndDeferWindowPos(hdwp);
            }
        }
    }

    fn passo_linha(&self) -> i32 {
        escalar_px(36, self.dpi.get()).max(16)
    }

    fn tratar_tecla(&self, vk: u32) -> bool {
        let Some(hwnd) = self.hwnd.get() else {
            return false;
        };
        if vk == u32::from(VK_ESCAPE.0) {
            // SAFETY: `hwnd` pertence a esta thread.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return true;
        }
        // SAFETY: lê o estado do teclado desta thread.
        if vk == u32::from(VK_C.0) && unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0 {
            self.copiar();
            return true;
        }
        if self.max_rolagem() == 0 {
            return false;
        }
        let atual = self.rolagem.get();
        let pagina = (self.altura_visivel.get() - self.passo_linha()).max(self.passo_linha());
        let passo = self.passo_linha();
        match vk {
            v if v == u32::from(VK_PRIOR.0) => {
                self.rolar_para(atual - pagina);
                true
            }
            v if v == u32::from(VK_NEXT.0) => {
                self.rolar_para(atual + pagina);
                true
            }
            v if v == u32::from(VK_HOME.0) => {
                self.rolar_para(0);
                true
            }
            v if v == u32::from(VK_END.0) => {
                self.rolar_para(self.max_rolagem());
                true
            }
            v if v == u32::from(VK_UP.0) => {
                self.rolar_para(atual - passo);
                true
            }
            v if v == u32::from(VK_DOWN.0) => {
                self.rolar_para(atual + passo);
                true
            }
            _ => false,
        }
    }

    fn tratar_vscroll(&self, wparam: WPARAM) {
        let max = self.max_rolagem();
        if max == 0 {
            return;
        }
        let codigo = (wparam.0 & 0xFFFF) as u32;
        let atual = self.rolagem.get();
        let pagina = (self.altura_visivel.get() - self.passo_linha()).max(self.passo_linha());
        let passo = self.passo_linha();
        let novo = match codigo {
            c if c == SB_LINEUP.0 as u32 => atual - passo,
            c if c == SB_LINEDOWN.0 as u32 => atual + passo,
            c if c == SB_PAGEUP.0 as u32 => atual - pagina,
            c if c == SB_PAGEDOWN.0 as u32 => atual + pagina,
            c if c == SB_TOP.0 as u32 => 0,
            c if c == SB_BOTTOM.0 as u32 => max,
            c if c == SB_THUMBTRACK.0 as u32 || c == SB_THUMBPOSITION.0 as u32 => {
                let mut si = SCROLLINFO {
                    cbSize: size_of::<SCROLLINFO>() as u32,
                    fMask: SIF_ALL,
                    ..Default::default()
                };
                if let Some(hwnd) = self.hwnd.get() {
                    // SAFETY: `hwnd` pertence a esta thread.
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::GetScrollInfo(
                            hwnd, SB_VERT, &mut si,
                        );
                    }
                    si.nTrackPos
                } else {
                    atual
                }
            }
            _ => atual,
        };
        self.rolar_para(novo);
    }

    fn tratar_roda(&self, wparam: WPARAM) {
        if self.max_rolagem() == 0 {
            return;
        }
        let delta = ((wparam.0 >> 16) as u16) as i16 as i32;
        if delta == 0 {
            return;
        }
        let passo = self.passo_linha();
        let desloc = -(delta * passo) / 120;
        let desloc = if desloc == 0 {
            if delta > 0 { -passo } else { passo }
        } else {
            desloc
        };
        self.rolar_para(self.rolagem.get() + desloc);
    }

    fn copiar(&self) {
        let Some(hwnd) = self.hwnd.get() else {
            return;
        };
        let texto = texto(&self.secoes.borrow());
        if (self.copiar_texto.get())(hwnd, &texto)
            && let Some(botao) = self.botao_copiar.get()
        {
            // SAFETY: o botão é filho da janela desta thread.
            unsafe {
                let _ = SetWindowTextW(botao, &HSTRING::from(COPIADO));
            }
        }
    }

    /// O Windows só tem botão claro para uma janela assim.
    fn desenhar_botao(&self, item: &DRAWITEMSTRUCT) {
        let cor = if item.itemState.0 & ODS_SELECTED.0 != 0 {
            COR_BOTAO_APERTADO
        } else {
            COR_BOTAO
        };
        let mut caixa = item.rcItem;
        let mut rotulo = [0u16; 16];
        // SAFETY: o DC e o botão vêm do Windows para este desenho; o pincel e a fonte são nossos.
        unsafe {
            let pincel = CreateSolidBrush(cor);
            FillRect(item.hDC, &caixa, pincel);
            let _ = DeleteObject(pincel.into());
            let antiga = SelectObject(item.hDC, self.fonte_texto.get().into());
            SetBkMode(item.hDC, TRANSPARENT);
            SetTextColor(item.hDC, COR_TEXTO);
            let n = GetWindowTextW(item.hwndItem, &mut rotulo).max(0) as usize;
            DrawTextW(
                item.hDC,
                &mut rotulo[..n],
                &mut caixa,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(item.hDC, antiga);
        }
    }

    fn restaurar_subclasse_botoes(&self) {
        let orig = self.botao_proc_original.replace(0);
        for btn in [self.botao_copiar.take(), self.botao_fechar.take()]
            .into_iter()
            .flatten()
        {
            // SAFETY: restaura o procedimento original do botão antes da destruição.
            unsafe {
                if IsWindow(Some(btn)).as_bool() {
                    if orig != 0 {
                        SetWindowLongPtrW(btn, GWLP_WNDPROC, orig);
                    }
                    SetWindowLongPtrW(btn, GWLP_USERDATA, 0);
                }
            }
        }
    }

    fn destruir_controles(&self) {
        self.restaurar_subclasse_botoes();
        let antigos = std::mem::take(&mut *self.controles.borrow_mut());
        for c in antigos {
            // SAFETY: cada controle filho pertence à janela desta thread.
            unsafe {
                if IsWindow(Some(c.hwnd)).as_bool() {
                    let _ = DestroyWindow(c.hwnd);
                }
            }
        }
    }

    fn liberar_gdi(&self) {
        let f_texto = self.fonte_texto.replace(HFONT::default());
        let f_titulo = self.fonte_titulo.replace(HFONT::default());
        let pincel = self.pincel_fundo.replace(HBRUSH::default());
        // SAFETY: cada objeto GDI foi criado por este struct e não está mais em uso.
        unsafe {
            if !f_texto.is_invalid() {
                let _ = DeleteObject(f_texto.into());
            }
            if !f_titulo.is_invalid() {
                let _ = DeleteObject(f_titulo.into());
            }
            if !pincel.is_invalid() {
                let _ = DeleteObject(pincel.into());
            }
        }
    }

    fn recriar_fontes(&self, dpi: u32) {
        let nova_texto = criar_fonte("Segoe UI", escalar_px(13, dpi), FW_NORMAL.0 as i32);
        let nova_titulo = criar_fonte(
            "Segoe UI Semibold",
            escalar_px(12, dpi),
            FW_SEMIBOLD.0 as i32,
        );
        let ant_texto = self.fonte_texto.replace(nova_texto);
        let ant_titulo = self.fonte_titulo.replace(nova_titulo);
        // SAFETY: fontes antigas já não serão referenciadas após a reconstrução dos controles.
        unsafe {
            if !ant_texto.is_invalid() {
                let _ = DeleteObject(ant_texto.into());
            }
            if !ant_titulo.is_invalid() {
                let _ = DeleteObject(ant_titulo.into());
            }
        }
    }

    fn construir_conteudo(&self, hwnd: HWND, area: AreaUtil, dpi: u32, instancia: HINSTANCE) {
        self.destruir_controles();
        self.dpi.set(dpi);
        self.recriar_fontes(dpi);
        self.rolagem.set(0);

        let f_texto = self.fonte_texto.get();
        let f_titulo = self.fonte_titulo.get();
        let secoes = self.secoes.borrow().clone();

        let px = |v: i32| escalar_px(v, dpi);
        let margem_x = px(24);
        let margem_topo_ini = px(6);
        let margem_base = px(24);
        let gap_x = px(20);
        let wrap_valor = px(340);
        let folga_texto = px(4);
        let espaco_linha = px(2);

        // SAFETY: obtém DC temporário da janela para medir texto com as fontes selecionadas.
        let hdc = unsafe { GetDC(Some(hwnd)) };
        let mut col0_w = px(80);
        let mut col1_w = px(80);
        for secao in &secoes {
            for (chave, valor) in &secao.linhas {
                let (kw, _) = medir_linha(hdc, f_texto, chave);
                col0_w = col0_w.max(kw + folga_texto);
                let (vw, _) = medir_quebrado(hdc, f_texto, valor, wrap_valor);
                col1_w = col1_w.max((vw + folga_texto).min(wrap_valor + folga_texto));
            }
        }
        // Os dois do mesmo tamanho, sem mudar quando "Copiar" vira "Copiado".
        let (btn_txt_w, btn_txt_h) = [COPIAR, COPIADO, FECHAR]
            .map(|rotulo| medir_linha(hdc, f_texto, rotulo))
            .into_iter()
            .fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        let btn_w = btn_txt_w + px(36);
        let btn_h = btn_txt_h + px(12);
        let gap_btn = px(8);
        col1_w = col1_w.max(btn_w * 2 + gap_btn - col0_w - gap_x);
        let largura_grid = col0_w + gap_x + col1_w;

        let mut novos = Vec::new();
        let mut y = margem_topo_ini;

        for secao in &secoes {
            y += px(14);
            let (_, th) = medir_quebrado(hdc, f_titulo, &secao.titulo, largura_grid);
            let th = th.max(px(16));
            if let Ok(ctrl) = criar_static(
                hwnd,
                instancia,
                ID_TITULO,
                &secao.titulo,
                margem_x,
                y,
                largura_grid,
                th,
                f_titulo,
            ) {
                novos.push(ControleFilho {
                    hwnd: ctrl,
                    x: margem_x,
                    y,
                    largura: largura_grid,
                    altura: th,
                });
            }
            y += th + px(4);

            for (chave, valor) in &secao.linhas {
                let (_, kh) = medir_linha(hdc, f_texto, chave);
                let (_, vh) = medir_quebrado(hdc, f_texto, valor, wrap_valor);
                let kh = kh.max(px(16));
                let vh = vh.max(px(16));
                let linha_h = kh.max(vh);

                if let Ok(c_chave) = criar_static(
                    hwnd, instancia, ID_CHAVE, chave, margem_x, y, col0_w, kh, f_texto,
                ) {
                    novos.push(ControleFilho {
                        hwnd: c_chave,
                        x: margem_x,
                        y,
                        largura: col0_w,
                        altura: kh,
                    });
                }
                if let Ok(c_valor) = criar_static(
                    hwnd,
                    instancia,
                    ID_VALOR,
                    valor,
                    margem_x + col0_w + gap_x,
                    y,
                    col1_w,
                    vh,
                    f_texto,
                ) {
                    novos.push(ControleFilho {
                        hwnd: c_valor,
                        x: margem_x + col0_w + gap_x,
                        y,
                        largura: col1_w,
                        altura: vh,
                    });
                }
                y += linha_h + espaco_linha;
            }
        }

        // SAFETY: libera o DC obtido por `GetDC`.
        unsafe {
            let _ = ReleaseDC(Some(hwnd), hdc);
        }

        y += px(16);
        let fechar_x = margem_x + largura_grid - btn_w;
        for (celula, id, rotulo, btn_x) in [
            (
                &self.botao_copiar,
                ID_BOTAO_COPIAR,
                COPIAR,
                fechar_x - gap_btn - btn_w,
            ),
            (&self.botao_fechar, ID_BOTAO_FECHAR, FECHAR, fechar_x),
        ] {
            let caixa = (btn_x, y, btn_w, btn_h);
            let Ok(btn) = criar_botao(hwnd, instancia, id, rotulo, caixa, f_texto) else {
                continue;
            };
            let ptr = self as *const EstadoDiag as isize;
            // SAFETY: subclasse do botão filho para encaminhar Esc/rolagem; restaurada em `destruir_controles`.
            unsafe {
                SetWindowLongPtrW(btn, GWLP_USERDATA, ptr);
                let orig = SetWindowLongPtrW(
                    btn,
                    GWLP_WNDPROC,
                    wndproc_botao as *const () as usize as isize,
                );
                self.botao_proc_original.set(orig);
            }
            celula.set(Some(btn));
            novos.push(ControleFilho {
                hwnd: btn,
                x: btn_x,
                y,
                largura: btn_w,
                altura: btn_h,
            });
        }
        y += btn_h + margem_base;

        *self.controles.borrow_mut() = novos;

        let largura_cliente = largura_grid + margem_x * 2;
        let altura_conteudo = y;

        let (_, nc_h) = tamanho_nao_cliente(ESTILO_BASE, ESTILO_EX, dpi);
        let altura_max_cliente = (area.altura() - px(72) - nc_h).max(px(180));
        let altura_visivel = altura_conteudo.min(altura_max_cliente);
        let precisa_rolagem = altura_conteudo > altura_visivel;

        self.altura_conteudo.set(altura_conteudo);
        self.altura_visivel.set(altura_visivel);

        let estilo = if precisa_rolagem {
            WINDOW_STYLE(ESTILO_BASE.0 | WS_VSCROLL.0)
        } else {
            ESTILO_BASE
        };
        let extra_scroll = if precisa_rolagem {
            // SAFETY: consulta a largura padrão da barra de rolagem vertical no DPI atual.
            unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, dpi) }
        } else {
            0
        };

        let mut rc = RECT {
            left: 0,
            top: 0,
            right: largura_cliente + extra_scroll,
            bottom: altura_visivel,
        };
        // SAFETY: ajusta o retângulo desejado para incluir bordas e barra de título no DPI atual.
        unsafe {
            let _ = AdjustWindowRectExForDpi(&mut rc, estilo, false, ESTILO_EX, dpi);
        }
        let win_w = rc.right - rc.left;
        let win_h = rc.bottom - rc.top;
        let x = area.esquerda + ((area.largura() - win_w) / 2).max(0);
        let y_win = area.topo + ((area.altura() - win_h) / 2).max(0);

        // SAFETY: aplica o estilo (com ou sem barra de rolagem), tamanho e posição na thread atual.
        unsafe {
            SetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWL_STYLE,
                estilo.0 as isize,
            );
            let _ = SetWindowTheme(hwnd, w!("DarkMode_Explorer"), None);
            let si = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_ALL,
                nMin: 0,
                nMax: if precisa_rolagem {
                    (altura_conteudo - 1).max(0)
                } else {
                    0
                },
                nPage: if precisa_rolagem {
                    altura_visivel.max(1) as u32
                } else {
                    0
                },
                nPos: 0,
                nTrackPos: 0,
            };
            SetScrollInfo(hwnd, SB_VERT, &si, true);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y_win,
                win_w,
                win_h,
                SWP_NOACTIVATE,
            );
        }
    }
}

struct ClasseDiag {
    instancia: HINSTANCE,
    registrada: bool,
}

impl ClasseDiag {
    fn garantir(instancia: HINSTANCE) -> Result<Self, Error> {
        let classe = WNDCLASSW {
            hInstance: instancia,
            lpszClassName: CLASSE_DIAGNOSTICO,
            lpfnWndProc: Some(wndproc_diag),
            // Sem cursor na classe, ficaria na tela o último cursor de outra janela.
            // SAFETY: cursor compartilhado do sistema, que não precisa ser liberado.
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }?,
            ..Default::default()
        };
        // SAFETY: `classe` contém ponteiros estáticos válidos nesta instância.
        let atom = unsafe { RegisterClassW(&classe) };
        if atom != 0 {
            return Ok(Self {
                instancia,
                registrada: true,
            });
        }
        let err = Error::from_thread();
        // ERROR_CLASS_ALREADY_EXISTS = 1410 (0x80070582)
        if err.code().0 == 0x80070582_u32 as i32 {
            return Ok(Self {
                instancia,
                registrada: false,
            });
        }
        Err(err)
    }
}

impl Drop for ClasseDiag {
    fn drop(&mut self) {
        if self.registrada {
            // SAFETY: todas as janelas desta instância já foram destruídas antes deste `Drop`.
            let _ = unsafe { UnregisterClassW(CLASSE_DIAGNOSTICO, Some(self.instancia)) };
        }
    }
}

/// Controlador da janela nativa de diagnóstico (uma única janela aberta por vez).
pub struct JanelaDiagnostico {
    estado: Box<EstadoDiag>,
    _classe: ClasseDiag,
    instancia: HINSTANCE,
}

impl JanelaDiagnostico {
    pub fn nova(excluir_captura: bool) -> Result<Self, Error> {
        Self::nova_com_opcoes(excluir_captura, true, None)
    }

    /// Cria a janela de diagnóstico com opções explícitas (usado em testes sem roubar foco).
    pub fn nova_com_opcoes(
        excluir_captura: bool,
        ativar: bool,
        dpi_forcado: Option<u32>,
    ) -> Result<Self, Error> {
        // SAFETY: obtém o handle do módulo do executável atual.
        let instancia: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
        let classe = ClasseDiag::garantir(instancia)?;
        let estado = Box::new(EstadoDiag {
            hwnd: Cell::new(None),
            botao_copiar: Cell::new(None),
            botao_fechar: Cell::new(None),
            botao_proc_original: Cell::new(0),
            copiar_texto: Cell::new(por_na_area_de_transferencia),
            pincel_fundo: Cell::new(HBRUSH::default()),
            fonte_texto: Cell::new(HFONT::default()),
            fonte_titulo: Cell::new(HFONT::default()),
            dpi: Cell::new(dpi_forcado.unwrap_or(DPI_BASE)),
            dpi_forcado: Cell::new(dpi_forcado),
            excluir_captura: Cell::new(excluir_captura),
            ativar: Cell::new(ativar),
            secoes: RefCell::new(Vec::new()),
            controles: RefCell::new(Vec::new()),
            altura_conteudo: Cell::new(0),
            altura_visivel: Cell::new(0),
            rolagem: Cell::new(0),
        });
        Ok(Self {
            estado,
            _classe: classe,
            instancia,
        })
    }

    /// Abre a janela de diagnóstico ou atualiza o conteúdo se ela já estiver aberta.
    pub fn mostrar(&self, secoes: &[Secao], ponto_monitor: (i32, i32)) -> Result<(), Error> {
        *self.estado.secoes.borrow_mut() = secoes.to_vec();
        let ponto = POINT {
            x: ponto_monitor.0,
            y: ponto_monitor.1,
        };
        let (area, dpi_mon) = obter_monitor_em_ponto(ponto);
        let dpi = self.estado.dpi_forcado.get().unwrap_or(dpi_mon);

        let hwnd = if let Some(existente) = self.estado.hwnd.get()
            // SAFETY: valida se o HWND ainda existe nesta thread.
            && unsafe { IsWindow(Some(existente)).as_bool() }
        {
            existente
        } else {
            self.criar_janela()?
        };

        self.estado
            .construir_conteudo(hwnd, area, dpi, self.instancia);
        self.aplicar_afinidade(hwnd, self.estado.excluir_captura.get());

        // SAFETY: exibe a janela (sem ativar quando `ativar == false`, ex. em testes).
        unsafe {
            if self.estado.ativar.get() {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                let _ = SetFocus(Some(hwnd));
            } else {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }

    fn criar_janela(&self) -> Result<HWND, Error> {
        // SAFETY: cria pincel sólido escuro para o fundo da janela e dos `STATIC`.
        let pincel = unsafe { CreateSolidBrush(COR_FUNDO) };
        if pincel.is_invalid() {
            return Err(Error::from_thread());
        }
        let antigo = self.estado.pincel_fundo.replace(pincel);
        if !antigo.is_invalid() {
            // SAFETY: libera eventual pincel anterior.
            unsafe {
                let _ = DeleteObject(antigo.into());
            }
        }

        // SAFETY: cria a janela de diagnóstico com barra de título e sem redimensionamento.
        let hwnd = unsafe {
            CreateWindowExW(
                ESTILO_EX,
                CLASSE_DIAGNOSTICO,
                w!("Noclip · Diagnóstico"),
                ESTILO_BASE,
                0,
                0,
                320,
                240,
                None,
                None,
                Some(self.instancia),
                None,
            )
        };
        let hwnd = match hwnd {
            Ok(h) => h,
            Err(e) => {
                self.estado.liberar_gdi();
                return Err(e);
            }
        };

        let ptr = &*self.estado as *const EstadoDiag as isize;
        // SAFETY: `self.estado` está em `Box` com endereço estável até `Drop`, onde a janela é destruída.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr);
            let escuro = BOOL(1);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&escuro as *const BOOL).cast::<c_void>(),
                size_of::<BOOL>() as u32,
            );
            let _ = SetWindowTheme(hwnd, w!("DarkMode_Explorer"), None);
        }
        self.estado.hwnd.set(Some(hwnd));
        Ok(hwnd)
    }

    fn aplicar_afinidade(&self, hwnd: HWND, excluir: bool) {
        let afinidade = if excluir {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        // SAFETY: `hwnd` pertence a esta thread.
        unsafe {
            let _ = SetWindowDisplayAffinity(hwnd, afinidade);
        }
    }

    pub fn definir_excluir_captura(&self, excluir: bool) {
        self.estado.excluir_captura.set(excluir);
        if let Some(hwnd) = self.estado.hwnd.get()
            // SAFETY: valida se a janela ainda está viva nesta thread.
            && unsafe { IsWindow(Some(hwnd)).as_bool() }
        {
            self.aplicar_afinidade(hwnd, excluir);
        }
    }

    pub fn fechar(&self) {
        if let Some(hwnd) = self.estado.hwnd.get() {
            // SAFETY: destrói a janela desta thread; `WM_DESTROY`/`WM_NCDESTROY` limpam o restante.
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
    }

    pub fn esta_aberta(&self) -> bool {
        self.estado.hwnd.get().is_some_and(|h| {
            // SAFETY: consulta de validade do HWND nesta thread.
            unsafe { IsWindow(Some(h)).as_bool() }
        })
    }

    pub fn hwnd(&self) -> Option<HWND> {
        self.estado.hwnd.get().filter(|&h| {
            // SAFETY: consulta de validade do HWND nesta thread.
            unsafe { IsWindow(Some(h)).as_bool() }
        })
    }

    pub fn hwnd_botao_fechar(&self) -> Option<HWND> {
        self.estado.botao_fechar.get().filter(|&h| {
            // SAFETY: consulta de validade do HWND nesta thread.
            unsafe { IsWindow(Some(h)).as_bool() }
        })
    }

    pub fn rolagem(&self) -> i32 {
        self.estado.rolagem.get()
    }

    pub fn max_rolagem(&self) -> i32 {
        self.estado.max_rolagem()
    }

    /// Retângulos de todos os controles filhos (em coordenadas de tela) para conferência em testes.
    pub fn retangulos_controles(&self) -> Vec<RetanguloPx> {
        let controles = self.estado.controles.borrow();
        let mut out = Vec::with_capacity(controles.len());
        for c in controles.iter() {
            let mut rc = RECT::default();
            // SAFETY: `c.hwnd` é um controle filho desta janela.
            if unsafe { GetWindowRect(c.hwnd, &mut rc) }.is_ok() {
                out.push(RetanguloPx {
                    x: rc.left,
                    y: rc.top,
                    largura: rc.right - rc.left,
                    altura: rc.bottom - rc.top,
                });
            }
        }
        out
    }

    /// Confere que as caixas têm tamanho, não se sobrepõem e cabem na largura da janela.
    /// O tamanho de cada caixa vem da medida do próprio texto (`DT_CALCRECT`).
    pub fn verificar_sem_corte_ou_sobreposicao(&self) -> Result<(), String> {
        let Some(hwnd) = self.hwnd() else {
            return Err("janela fechada".to_owned());
        };
        let controles = self.estado.controles.borrow();
        let mut rects: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(controles.len());
        for (i, c) in controles.iter().enumerate() {
            if c.largura <= 0 || c.altura <= 0 {
                return Err(format!("controle {i} tem tamanho inválido"));
            }
            let r = (c.x, c.y, c.x + c.largura, c.y + c.altura);
            for (j, prev) in rects.iter().enumerate() {
                let inter_x = r.0 < prev.2 && prev.0 < r.2;
                let inter_y = r.1 < prev.3 && prev.1 < r.3;
                if inter_x && inter_y {
                    return Err(format!(
                        "controles {j} e {i} se sobrepõem: {prev:?} vs {r:?}"
                    ));
                }
            }
            rects.push(r);
        }
        let mut cli = RECT::default();
        // SAFETY: `hwnd` é uma janela válida desta thread.
        if unsafe { GetClientRect(hwnd, &mut cli) }.is_ok() {
            let cli_w = cli.right - cli.left;
            for (i, c) in controles.iter().enumerate() {
                if c.x < 0 || c.x + c.largura > cli_w {
                    return Err(format!(
                        "controle {i} ultrapassa largura cliente ({cli_w}): x={} w={}",
                        c.x, c.largura
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Drop for JanelaDiagnostico {
    fn drop(&mut self) {
        self.fechar();
        self.estado.destruir_controles();
        self.estado.liberar_gdi();
    }
}

fn criar_fonte(familia: &str, altura_px: i32, peso: i32) -> HFONT {
    let mut lf = LOGFONTW {
        lfHeight: -altura_px.max(8),
        lfWeight: peso,
        lfCharSet: DEFAULT_CHARSET,
        lfOutPrecision: OUT_DEFAULT_PRECIS,
        lfClipPrecision: CLIP_DEFAULT_PRECIS,
        lfQuality: CLEARTYPE_QUALITY,
        lfPitchAndFamily: DEFAULT_PITCH.0 | FF_DONTCARE.0,
        ..Default::default()
    };
    for (dst, ch) in lf.lfFaceName.iter_mut().zip(familia.encode_utf16()) {
        *dst = ch;
    }
    // SAFETY: `lf` está completamente inicializado.
    unsafe { CreateFontIndirectW(&lf) }
}

fn medir_linha(hdc: HDC, fonte: HFONT, texto: &str) -> (i32, i32) {
    let mut utf16: Vec<u16> = texto.encode_utf16().collect();
    if utf16.is_empty() {
        utf16.push(b' ' as u16);
    }
    let mut rc = RECT::default();
    // SAFETY: seleciona a fonte no DC temporário, mede e restaura a fonte anterior.
    unsafe {
        let ant = SelectObject(hdc, fonte.into());
        let _ = DrawTextW(
            hdc,
            &mut utf16,
            &mut rc,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(hdc, ant);
    }
    ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1))
}

fn medir_quebrado(hdc: HDC, fonte: HFONT, texto: &str, largura_max: i32) -> (i32, i32) {
    let mut utf16: Vec<u16> = texto.encode_utf16().collect();
    if utf16.is_empty() {
        utf16.push(b' ' as u16);
    }
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: largura_max.max(1),
        bottom: 0,
    };
    // SAFETY: seleciona a fonte no DC temporário, mede com quebra de linha e restaura a anterior.
    unsafe {
        let ant = SelectObject(hdc, fonte.into());
        let _ = DrawTextW(
            hdc,
            &mut utf16,
            &mut rc,
            DT_CALCRECT | DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL,
        );
        SelectObject(hdc, ant);
    }
    ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1))
}

const SS_LEFT_BITS: u32 = 0x0000;
const SS_NOPREFIX_BITS: u32 = 0x0080;

#[allow(clippy::too_many_arguments)]
fn criar_static(
    pai: HWND,
    instancia: HINSTANCE,
    id: isize,
    texto: &str,
    x: i32,
    y: i32,
    largura: i32,
    altura: i32,
    fonte: HFONT,
) -> Result<HWND, Error> {
    let utf16: Vec<u16> = texto.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: cria controle `STATIC` filho da janela desta thread e aplica a fonte.
    let ctrl = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            PCWSTR(utf16.as_ptr()),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT_BITS | SS_NOPREFIX_BITS),
            x,
            y,
            largura.max(1),
            altura.max(1),
            Some(pai),
            Some(HMENU(id as *mut c_void)),
            Some(instancia),
            None,
        )
    }?;
    // SAFETY: aplica a fonte válida ao controle filho recém-criado.
    unsafe {
        SendMessageW(
            ctrl,
            WM_SETFONT,
            Some(WPARAM(fonte.0 as usize)),
            Some(LPARAM(0)),
        );
    }
    Ok(ctrl)
}

/// `false` se outro programa estiver usando a área de transferência agora.
fn por_na_area_de_transferencia(dono: HWND, texto: &str) -> bool {
    let dados: Vec<u16> = texto.encode_utf16().chain([0]).collect();
    // SAFETY: `dono` é desta thread. O bloco tem o tamanho de `dados`; aceito por
    // `SetClipboardData` ele passa a ser do Windows, recusado é liberado aqui.
    unsafe {
        if OpenClipboard(Some(dono)).is_err() {
            return false;
        }
        let copiar = || {
            EmptyClipboard().ok()?;
            let bloco = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&*dados)).ok()?;
            let destino = GlobalLock(bloco).cast::<u16>();
            if !destino.is_null() {
                destino.copy_from_nonoverlapping(dados.as_ptr(), dados.len());
                let _ = GlobalUnlock(bloco);
                let formato = u32::from(CF_UNICODETEXT.0);
                if SetClipboardData(formato, Some(HANDLE(bloco.0))).is_ok() {
                    return Some(());
                }
            }
            let _ = GlobalFree(Some(bloco));
            None
        };
        let copiou = copiar().is_some();
        let _ = CloseClipboard();
        copiou
    }
}

fn criar_botao(
    pai: HWND,
    instancia: HINSTANCE,
    id: isize,
    rotulo: &str,
    (x, y, largura, altura): (i32, i32, i32, i32),
    fonte: HFONT,
) -> Result<HWND, Error> {
    // SAFETY: cria controle `BUTTON` nativo filho da janela desta thread.
    let btn = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            &HSTRING::from(rotulo),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            x,
            y,
            largura.max(1),
            altura.max(1),
            Some(pai),
            Some(HMENU(id as *mut c_void)),
            Some(instancia),
            None,
        )
    }?;
    // SAFETY: aplica a fonte ao botão recém-criado.
    unsafe {
        SendMessageW(
            btn,
            WM_SETFONT,
            Some(WPARAM(fonte.0 as usize)),
            Some(LPARAM(0)),
        );
    }
    Ok(btn)
}

fn tamanho_nao_cliente(estilo: WINDOW_STYLE, estilo_ex: WINDOW_EX_STYLE, dpi: u32) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 100,
        bottom: 100,
    };
    // SAFETY: `AdjustWindowRectExForDpi` é puro sobre `rc`.
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut rc, estilo, false, estilo_ex, dpi);
    }
    ((rc.right - rc.left) - 100, (rc.bottom - rc.top) - 100)
}

fn obter_monitor_em_ponto(ponto: POINT) -> (AreaUtil, u32) {
    // SAFETY: `MonitorFromPoint` retorna um `HMONITOR` válido.
    let monitor = unsafe { MonitorFromPoint(ponto, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info.cbSize` preenchido corretamente.
    let area = if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        AreaUtil {
            esquerda: info.rcWork.left,
            topo: info.rcWork.top,
            direita: info.rcWork.right,
            base: info.rcWork.bottom,
        }
    } else {
        AreaUtil {
            esquerda: 0,
            topo: 0,
            direita: 1920,
            base: 1080,
        }
    };
    let mut dpi_x = DPI_BASE;
    let mut dpi_y = DPI_BASE;
    // SAFETY: `monitor` é válido e os ponteiros de saída são válidos.
    let dpi = if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
        .is_ok()
        && dpi_x > 0
    {
        dpi_x
    } else {
        DPI_BASE
    };
    (area, dpi)
}

unsafe fn obter_estado<'a>(hwnd: HWND) -> Option<&'a EstadoDiag> {
    // SAFETY: lê o ponteiro gravado em `GWLP_USERDATA` desta janela.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const EstadoDiag;
    if ptr.is_null() {
        None
    } else {
        // SAFETY: enquanto `GWLP_USERDATA != 0`, o `Box<EstadoDiag>` está vivo nesta thread.
        Some(unsafe { &*ptr })
    }
}

extern "system" fn wndproc_botao(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: estamos na thread da janela; `obter_estado` é `None` após restaurar subclasse.
    let estado = unsafe { obter_estado(hwnd) };
    let orig = estado.map_or(0, |e| e.botao_proc_original.get());
    if msg == WM_KEYDOWN
        && let Some(est) = estado
        && est.tratar_tecla(wparam.0 as u32)
    {
        return LRESULT(0);
    }
    if orig != 0 {
        // SAFETY: `orig` é o WNDPROC original do controle `BUTTON` obtido por `SetWindowLongPtrW`.
        let proc_fn: windows::Win32::UI::WindowsAndMessaging::WNDPROC = Some(unsafe {
            std::mem::transmute::<
                isize,
                unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            >(orig)
        });
        // SAFETY: encaminha a mensagem ao procedimento original do botão.
        return unsafe { CallWindowProcW(proc_fn, hwnd, msg, wparam, lparam) };
    }
    // SAFETY: fallback padrão do Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

extern "system" fn wndproc_diag(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: estamos na thread da janela; `obter_estado` retorna `None` após `WM_NCDESTROY`.
    let estado = unsafe { obter_estado(hwnd) };

    if let Some(est) = estado {
        match msg {
            WM_ERASEBKGND => {
                let pincel = est.pincel_fundo.get();
                if !pincel.is_invalid() {
                    let hdc = HDC(wparam.0 as *mut c_void);
                    let mut rc = RECT::default();
                    // SAFETY: preenche a área cliente com a cor de fundo escura.
                    unsafe {
                        if GetClientRect(hwnd, &mut rc).is_ok() {
                            FillRect(hdc, &rc, pincel);
                            return LRESULT(1);
                        }
                    }
                }
            }
            WM_CTLCOLORSTATIC => {
                let hdc = HDC(wparam.0 as *mut c_void);
                let ctrl = HWND(lparam.0 as *mut c_void);
                // SAFETY: lê o ID do controle filho para escolher a cor do texto.
                let id = unsafe { GetWindowLongPtrW(ctrl, GWLP_ID) };
                let cor = match id {
                    ID_TITULO => COR_TITULO,
                    ID_CHAVE => COR_MUTED,
                    _ => COR_TEXTO,
                };
                // SAFETY: configura cor de texto e fundo no DC do controle `STATIC`.
                unsafe {
                    SetTextColor(hdc, cor);
                    SetBkColor(hdc, COR_FUNDO);
                }
                return LRESULT(est.pincel_fundo.get().0 as isize);
            }
            WM_DRAWITEM => {
                // SAFETY: em `WM_DRAWITEM`, `lparam` aponta para um `DRAWITEMSTRUCT` válido.
                if let Some(item) = unsafe { (lparam.0 as *const DRAWITEMSTRUCT).as_ref() } {
                    est.desenhar_botao(item);
                    return LRESULT(1);
                }
            }
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as isize;
                let notif = ((wparam.0 >> 16) & 0xFFFF) as u32;
                if id == ID_BOTAO_COPIAR && notif == BN_CLICKED {
                    est.copiar();
                    return LRESULT(0);
                }
                if id == ID_BOTAO_FECHAR && notif == BN_CLICKED {
                    // SAFETY: fecha a janela ao clicar em "Fechar".
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return LRESULT(0);
                }
            }
            WM_KEYDOWN => {
                if est.tratar_tecla(wparam.0 as u32) {
                    return LRESULT(0);
                }
            }
            WM_MOUSEWHEEL => {
                est.tratar_roda(wparam);
                return LRESULT(0);
            }
            WM_VSCROLL => {
                est.tratar_vscroll(wparam);
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                let novo_dpi = est
                    .dpi_forcado
                    .get()
                    .unwrap_or((wparam.0 & 0xFFFF) as u32)
                    .max(DPI_BASE);
                // O retângulo sugerido já está no monitor para onde a janela foi.
                // SAFETY: em `WM_DPICHANGED`, `lparam` aponta para um `RECT` válido.
                let sugerido = unsafe { (lparam.0 as *const RECT).as_ref() };
                let Some(rc) = sugerido else {
                    return LRESULT(0);
                };
                let (area, _) = obter_monitor_em_ponto(POINT {
                    x: rc.left + (rc.right - rc.left) / 2,
                    y: rc.top + (rc.bottom - rc.top) / 2,
                });
                // SAFETY: obtém o handle do módulo para reconstruir controles no novo DPI.
                if let Ok(inst) = unsafe { GetModuleHandleW(None) } {
                    est.construir_conteudo(hwnd, area, novo_dpi, inst.into());
                }
                return LRESULT(0);
            }
            WM_CLOSE => {
                // SAFETY: destrói a janela ao receber `WM_CLOSE`.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                est.restaurar_subclasse_botoes();
                est.controles.borrow_mut().clear();
                est.hwnd.set(None);
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                est.liberar_gdi();
                // SAFETY: zera `GWLP_USERDATA` antes de a janela desaparecer de vez.
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }

    // SAFETY: encaminha mensagens não tratadas ao procedimento padrão do Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    thread_local! {
        static COPIADO_NO_TESTE: RefCell<String> = const { RefCell::new(String::new()) };
    }

    #[test]
    fn copiar_leva_o_texto_inteiro_e_avisa_no_botao() {
        let diag = JanelaDiagnostico::nova_com_opcoes(true, false, Some(96)).unwrap();
        diag.estado.copiar_texto.set(|_, texto| {
            COPIADO_NO_TESTE.set(texto.to_owned());
            true
        });
        let secoes = [Secao {
            titulo: "Programa".into(),
            linhas: vec![("Versão".into(), "1.2.3".into())],
        }];
        diag.mostrar(&secoes, (0, 0)).unwrap();
        diag.verificar_sem_corte_ou_sobreposicao().unwrap();
        let hwnd = diag.hwnd().unwrap();
        // SAFETY: as janelas são desta thread; `rotulo` é um buffer próprio.
        let rotulo = unsafe {
            SendMessageW(
                hwnd,
                WM_COMMAND,
                Some(WPARAM(ID_BOTAO_COPIAR as usize)),
                Some(LPARAM(0)),
            );
            let mut rotulo = [0; 32];
            let n = GetWindowTextW(diag.estado.botao_copiar.get().unwrap(), &mut rotulo);
            String::from_utf16_lossy(&rotulo[..n as usize])
        };
        assert_eq!(COPIADO_NO_TESTE.take(), texto(&secoes));
        assert_eq!(rotulo, COPIADO);
    }
}
