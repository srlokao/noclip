//! Campo de texto nativo (`EDIT` multilinha) em janela popup própria com fundo transparente
//! por cor-chave (`WS_EX_LAYERED` + `LWA_COLORKEY`), posicionada sobre `Area::Entry`.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    mem,
};

use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, CreateBitmap, CreateFontIndirectW,
            CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH, DeleteObject, FF_DONTCARE, FW_NORMAL,
            FillRect, GetDC, GetTextMetricsW, HBITMAP, HBRUSH, HFONT, LOGFONTW, OUT_DEFAULT_PRECIS,
            ReleaseDC, SelectObject, SetBkColor, SetTextColor, TEXTMETRICW,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            LibraryLoader::GetModuleHandleW,
            Threading::{AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId},
        },
        UI::{
            Accessibility::{CLSID_AccPropServices, IAccPropServices, PROPID_ACC_NAME},
            Controls::{
                EM_EMPTYUNDOBUFFER, EM_GETFIRSTVISIBLELINE, EM_GETLINECOUNT, EM_GETSEL,
                EM_LIMITTEXT, EM_LINESCROLL, EM_REPLACESEL, EM_SCROLLCARET, EM_SETMARGINS,
                EM_SETSEL,
            },
            Input::KeyboardAndMouse::{
                GetKeyState, SetFocus, VK_BACK, VK_CONTROL, VK_ESCAPE, VK_F1, VK_MENU,
                VK_PROCESSKEY, VK_RETURN, VK_SHIFT,
            },
            WindowsAndMessaging::{
                BringWindowToTop, CHILDID_SELF, CallWindowProcW, CreateCaret, CreateWindowExW,
                DefWindowProcW, DestroyWindow, EC_LEFTMARGIN, EC_RIGHTMARGIN, EN_CHANGE,
                ES_AUTOVSCROLL, ES_LEFT, ES_MULTILINE, ES_WANTRETURN, GWLP_USERDATA, GWLP_WNDPROC,
                GetCaretPos, GetClientRect, GetForegroundWindow, GetWindowLongPtrW,
                GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HMENU,
                HWND_TOPMOST, IsIconic, IsWindow, LWA_ALPHA, LWA_COLORKEY, OBJID_CLIENT,
                RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
                SendMessageW, SetCaretPos, SetForegroundWindow, SetLayeredWindowAttributes,
                SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowCaret, ShowWindow,
                UnregisterClassW, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_CHAR, WM_COMMAND,
                WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_ERASEBKGND, WM_GETOBJECT,
                WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_MOUSEACTIVATE,
                WM_SETFOCUS, WM_SETFONT, WM_SETTEXT, WNDCLASSW, WNDPROC, WS_CHILD, WS_EX_LAYERED,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
            },
        },
    },
    core::{Error, HSTRING, PCWSTR, w},
};

use crate::{
    janela::RetanguloPx,
    vistas::{ACCENT, ENTRY_FONT_FAMILY, ENTRY_FONT_PX, ENTRY_LINE, MAX_LINES},
};

/// Classe da janela popup que hospeda o controle `EDIT`.
pub const CLASSE_CAMPO: PCWSTR = w!("Noclip_Campo");

/// Cor-chave transparente: quase o preto da ilha, para a beirada das letras não ter contorno.
const CHAVE: u8 = 1;
const COR_CHAVE: COLORREF = COLORREF(CHAVE as u32 * 0x01_01_01);
/// Cursor de texto, em medidas lógicas.
const CURSOR_LARGURA: f32 = 2.0;
const CURSOR_ALTURA: f32 = 20.0;
const COR_TEXTO: COLORREF = COLORREF(255 | (255 << 8) | (255 << 16));
const DPI_BASE: u32 = 96;
const ID_CONTROLE_EDIT: usize = 101;
/// Limite explícito de caracteres (o padrão do `EDIT` é ~30 mil).
pub const LIMITE_TEXTO_CAMPO: usize = 1_000_000;

/// Eventos emitidos pelo campo de texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventoCampo {
    Mudou { rascunho: bool, linhas: usize },
    Enviar,
    Escape,
    Diagnostico,
}

/// Estado das teclas modificadoras (usado no tratamento de teclas e em testes sem teclado real).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modificadores {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Modificadores {
    fn atuais() -> Self {
        // SAFETY: consulta o estado lógico das teclas modificadoras na thread atual.
        unsafe {
            Self {
                ctrl: (GetKeyState(i32::from(VK_CONTROL.0)) as u16 & 0x8000) != 0,
                shift: (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0,
                alt: (GetKeyState(i32::from(VK_MENU.0)) as u16 & 0x8000) != 0,
            }
        }
    }
}

type CallbackCampo = Box<dyn FnMut(EventoCampo)>;

struct EstadoCampo {
    hwnd: HWND,
    edit: HWND,
    edit_proc_original: Cell<isize>,
    pincel_fundo: HBRUSH,
    fonte: Cell<HFONT>,
    /// O desenho do cursor de texto em uso.
    cursor: Cell<HBITMAP>,
    dpi: Cell<u32>,
    dy_texto: Cell<i32>,
    caixa: Cell<Option<RetanguloPx>>,
    visivel: Cell<bool>,
    opaco: Cell<bool>,
    anterior: Cell<Option<HWND>>,
    compondo_ime: Cell<bool>,
    suprimir_change: Cell<bool>,
    ultimo_aviso: Cell<Option<(bool, usize)>>,
    fila: RefCell<VecDeque<EventoCampo>>,
    emitindo: Cell<bool>,
    on_evento: RefCell<Option<CallbackCampo>>,
    /// Como o leitor de tela chama o campo. Só vai para o Windows depois que alguém pergunta.
    nome_leitor: Cell<&'static str>,
    nomeador: RefCell<Option<IAccPropServices>>,
}

impl EstadoCampo {
    fn emitir(&self, evento: EventoCampo) {
        self.fila.borrow_mut().push_back(evento);
        if self.emitindo.replace(true) {
            return;
        }
        loop {
            let Some(ev) = self.fila.borrow_mut().pop_front() else {
                break;
            };
            let cb = self.on_evento.borrow_mut().take();
            if let Some(mut f) = cb {
                f(ev);
                self.on_evento.borrow_mut().get_or_insert(f);
            }
        }
        self.emitindo.set(false);
    }

    fn texto_utf16(&self) -> Vec<u16> {
        // SAFETY: `self.edit` é um controle `EDIT` válido pertencente a esta thread.
        unsafe {
            let len = GetWindowTextLengthW(self.edit);
            if len <= 0 {
                return Vec::new();
            }
            let mut buf = vec![0u16; len as usize + 1];
            let lidos = GetWindowTextW(self.edit, &mut buf) as usize;
            buf.truncate(lidos);
            buf
        }
    }

    fn texto(&self) -> String {
        let bruto = String::from_utf16_lossy(&self.texto_utf16());
        bruto.replace("\r\n", "\n").replace('\r', "\n")
    }

    fn tem_texto(&self) -> bool {
        // SAFETY: `self.edit` pertence a esta thread.
        unsafe { GetWindowTextLengthW(self.edit) > 0 }
    }

    fn linhas(&self) -> usize {
        if self.caixa.get().is_none() {
            return 1;
        }
        // SAFETY: `EM_GETLINECOUNT` consulta o total de linhas exibidas no `EDIT`.
        let n =
            unsafe { SendMessageW(self.edit, EM_GETLINECOUNT, Some(WPARAM(0)), Some(LPARAM(0))) }.0;
        (n.max(1) as usize).min(MAX_LINES)
    }

    fn ajustar_rolagem(&self) {
        let linhas = self.linhas();
        // SAFETY: `self.edit` pertence a esta thread.
        unsafe {
            if linhas < MAX_LINES {
                let primeiro = SendMessageW(
                    self.edit,
                    EM_GETFIRSTVISIBLELINE,
                    Some(WPARAM(0)),
                    Some(LPARAM(0)),
                )
                .0;
                if primeiro > 0 {
                    SendMessageW(
                        self.edit,
                        EM_LINESCROLL,
                        Some(WPARAM(0)),
                        Some(LPARAM(-primeiro)),
                    );
                }
            } else {
                SendMessageW(self.edit, EM_SCROLLCARET, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    }

    fn verificar_mudanca(&self) {
        self.ajustar_rolagem();
        let estado = (self.tem_texto(), self.linhas());
        if self.ultimo_aviso.get() != Some(estado) {
            self.ultimo_aviso.set(Some(estado));
            self.emitir(EventoCampo::Mudou {
                rascunho: estado.0,
                linhas: estado.1,
            });
        }
    }

    fn definir_texto(&self, valor: &str) {
        let normalizado = valor.replace("\r\n", "\n").replace('\r', "\n");
        let com_crlf = normalizado.replace('\n', "\r\n");
        let utf16: Vec<u16> = com_crlf.encode_utf16().chain(std::iter::once(0)).collect();
        self.suprimir_change.set(true);
        // SAFETY: `utf16` é terminado em NUL e `self.edit` pertence a esta thread.
        unsafe {
            SendMessageW(
                self.edit,
                WM_SETTEXT,
                Some(WPARAM(0)),
                Some(LPARAM(utf16.as_ptr() as isize)),
            );
        }
        self.suprimir_change.set(false);
        self.verificar_mudanca();
    }

    fn limpar(&self) {
        self.suprimir_change.set(true);
        // SAFETY: limpa o texto e o histórico de desfazer do `EDIT` desta thread.
        unsafe {
            SendMessageW(
                self.edit,
                WM_SETTEXT,
                Some(WPARAM(0)),
                Some(LPARAM(w!("").as_ptr() as isize)),
            );
            SendMessageW(
                self.edit,
                EM_EMPTYUNDOBUFFER,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            );
        }
        self.suprimir_change.set(false);
        self.ajustar_rolagem();
        self.ultimo_aviso.set(Some((false, 1)));
        self.emitir(EventoCampo::Mudou {
            rascunho: false,
            linhas: 1,
        });
    }

    fn selecao(&self) -> (u32, u32) {
        let mut inicio = 0u32;
        let mut fim = 0u32;
        // SAFETY: `inicio` e `fim` são ponteiros válidos para `u32` recebendo os limites da seleção.
        unsafe {
            SendMessageW(
                self.edit,
                EM_GETSEL,
                Some(WPARAM((&mut inicio as *mut u32) as usize)),
                Some(LPARAM((&mut fim as *mut u32) as isize)),
            );
        }
        (inicio, fim)
    }

    /// Troca o cursor do `EDIT` por um magenta.
    fn vestir_cursor(&self) {
        let scale = self.dpi.get() as f32 / DPI_BASE as f32;
        let medida = |v: f32| (v * scale).round().max(1.0) as i32;
        let (w, h) = (medida(CURSOR_LARGURA), medida(CURSOR_ALTURA));
        // O Windows inverte os pontos de baixo com os do desenho: a cor já vai com o fundo dentro.
        let [r, g, b, _] = ACCENT.map(|c| c ^ CHAVE);
        let pontos = [b, g, r, 0].repeat((w * h) as usize);
        // SAFETY: `pontos` tem `w * h` pontos de 32 bits. O desenho anterior só é apagado depois de o
        // cursor novo tomar o lugar dele, e o atual fica guardado enquanto existir.
        unsafe {
            let desenho = CreateBitmap(w, h, 1, 32, Some(pontos.as_ptr().cast()));
            if desenho.is_invalid() {
                return;
            }
            let mut onde = POINT::default();
            let _ = GetCaretPos(&mut onde);
            if CreateCaret(self.edit, Some(desenho), w, h).is_err() {
                let _ = DeleteObject(desenho.into());
                return;
            }
            let _ = SetCaretPos(onde.x, onde.y);
            let _ = ShowCaret(Some(self.edit));
            let antigo = self.cursor.replace(desenho);
            if !antigo.is_invalid() {
                let _ = DeleteObject(antigo.into());
            }
        }
    }

    fn definir_selecao(&self, inicio: u32, fim: u32) {
        // SAFETY: `self.edit` pertence a esta thread.
        unsafe {
            SendMessageW(
                self.edit,
                EM_SETSEL,
                Some(WPARAM(inicio as usize)),
                Some(LPARAM(fim as isize)),
            );
        }
    }

    fn inserir_quebra_linha(&self) {
        let crlf = w!("\r\n");
        // SAFETY: `EM_REPLACESEL` com `WPARAM(1)` insere `\r\n` permitindo desfazer.
        unsafe {
            SendMessageW(
                self.edit,
                EM_REPLACESEL,
                Some(WPARAM(1)),
                Some(LPARAM(crlf.as_ptr() as isize)),
            );
        }
        self.verificar_mudanca();
    }

    fn apagar_palavra_anterior(&self) {
        let (inicio, fim) = self.selecao();
        if inicio != fim {
            // SAFETY: apaga a seleção atual permitindo desfazer.
            unsafe {
                SendMessageW(
                    self.edit,
                    EM_REPLACESEL,
                    Some(WPARAM(1)),
                    Some(LPARAM(w!("").as_ptr() as isize)),
                );
            }
            self.verificar_mudanca();
            return;
        }
        if inicio == 0 {
            return;
        }
        let buf = self.texto_utf16();
        let pos = (inicio as usize).min(buf.len());
        let novo_inicio = recuar_palavra_utf16(&buf, pos);
        if novo_inicio < pos {
            self.definir_selecao(novo_inicio as u32, pos as u32);
            // SAFETY: apaga o trecho da palavra anterior permitindo desfazer.
            unsafe {
                SendMessageW(
                    self.edit,
                    EM_REPLACESEL,
                    Some(WPARAM(1)),
                    Some(LPARAM(w!("").as_ptr() as isize)),
                );
            }
            self.verificar_mudanca();
        }
    }

    /// Trata uma tecla pressionada com os modificadores informados.
    /// Devolve `true` se a tecla foi consumida e não deve ir ao `EDIT` nativo.
    fn tratar_tecla_down(&self, vk: u32, mods: Modificadores) -> bool {
        if vk == u32::from(VK_PROCESSKEY.0) {
            return false;
        }
        if vk == u32::from(VK_RETURN.0) {
            if self.compondo_ime.get() {
                return false;
            }
            if mods.shift && !mods.ctrl && !mods.alt {
                self.inserir_quebra_linha();
            } else if !mods.alt {
                self.emitir(EventoCampo::Enviar);
            } else {
                return false;
            }
            return true;
        }
        if vk == u32::from(VK_ESCAPE.0) && !mods.ctrl && !mods.alt {
            self.emitir(EventoCampo::Escape);
            return true;
        }
        if vk == u32::from(VK_F1.0) && !mods.ctrl && !mods.alt && !mods.shift {
            self.emitir(EventoCampo::Diagnostico);
            return true;
        }
        if mods.ctrl && !mods.alt && vk == u32::from(b'A') {
            // SAFETY: seleciona todo o conteúdo do controle `EDIT`.
            unsafe {
                SendMessageW(self.edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            }
            return true;
        }
        if mods.ctrl && !mods.alt && vk == u32::from(VK_BACK.0) {
            self.apagar_palavra_anterior();
            return true;
        }
        false
    }

    fn posicionar_edit_interno(&self, largura: i32, altura: i32) {
        let dy = self.dy_texto.get();
        let edit_h = (altura - dy).max(1);
        // SAFETY: ajusta o controle filho dentro da janela popup desta thread.
        unsafe {
            let _ = SetWindowPos(
                self.edit,
                None,
                0,
                dy,
                largura.max(1),
                edit_h,
                SWP_NOACTIVATE,
            );
        }
    }

    fn posicionar(&self, caixa: RetanguloPx, opaco: bool) {
        let mudou_caixa = self.caixa.get() != Some(caixa);
        let redimensionou = self
            .caixa
            .get()
            .is_none_or(|c| c.largura != caixa.largura || c.altura != caixa.altura);
        if mudou_caixa {
            self.caixa.set(Some(caixa));
            // SAFETY: reposiciona a janela popup no topo sem ativá-la.
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    caixa.x,
                    caixa.y,
                    caixa.largura.max(1),
                    caixa.altura.max(1),
                    SWP_NOACTIVATE,
                );
            }
            if redimensionou {
                self.posicionar_edit_interno(caixa.largura, caixa.altura);
                self.verificar_mudanca();
            }
        }
        if !self.visivel.get() {
            // SAFETY: inicia invisível (alfa 0) para receber teclado durante o morph sem piscar.
            unsafe {
                let _ =
                    SetLayeredWindowAttributes(self.hwnd, COR_CHAVE, 0, LWA_COLORKEY | LWA_ALPHA);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            self.visivel.set(true);
            self.opaco.set(false);
        }
        if opaco != self.opaco.get() {
            let alfa = if opaco { 255 } else { 0 };
            // SAFETY: atualiza opacidade mantendo a cor-chave transparente.
            unsafe {
                let _ = SetLayeredWindowAttributes(
                    self.hwnd,
                    COR_CHAVE,
                    alfa,
                    LWA_COLORKEY | LWA_ALPHA,
                );
            }
            self.opaco.set(opaco);
        }
    }

    fn atualizar_escala(&self, dpi: u32) {
        let dpi = if dpi == 0 { DPI_BASE } else { dpi };
        if dpi == self.dpi.get() {
            return;
        }
        let (sel_inicio, sel_fim) = self.selecao();
        let (nova_fonte, novo_dy) = criar_fonte_e_deslocamento(self.edit, dpi);
        let antiga = self.fonte.replace(nova_fonte);
        self.dpi.set(dpi);
        self.dy_texto.set(novo_dy);
        // SAFETY: aplica a nova fonte ao `EDIT` e libera a fonte GDI anterior.
        unsafe {
            SendMessageW(
                self.edit,
                WM_SETFONT,
                Some(WPARAM(nova_fonte.0 as usize)),
                Some(LPARAM(1)),
            );
            SendMessageW(
                self.edit,
                EM_SETMARGINS,
                Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)),
                Some(LPARAM(0)),
            );
            if !antiga.is_invalid() {
                let _ = DeleteObject(antiga.into());
            }
        }
        if let Some(caixa) = self.caixa.get() {
            self.posicionar_edit_interno(caixa.largura, caixa.altura);
        }
        self.definir_selecao(sel_inicio, sel_fim);
        self.verificar_mudanca();
        // Trocar a fonte com o foco refaz o cursor, que volta a ser o do Windows.
        if self.tem_foco() {
            self.vestir_cursor();
        }
    }

    fn lembrar_anterior(&self) {
        // SAFETY: consulta a janela em primeiro plano e verifica se pertence a outro processo.
        unsafe {
            let frente = GetForegroundWindow();
            if !frente.is_invalid() && !eh_do_nosso_processo(frente) {
                self.anterior.set(Some(frente));
            }
        }
    }

    fn tem_foco(&self) -> bool {
        // SAFETY: consulta a janela atualmente em primeiro plano.
        unsafe { GetForegroundWindow() == self.hwnd }
    }

    fn tomar_foco(&self) {
        self.lembrar_anterior();
        trazer_para_frente(self.hwnd);
        // SAFETY: entrega o foco de teclado ao controle `EDIT` desta thread.
        unsafe {
            let _ = SetFocus(Some(self.edit));
        }
    }

    fn pedir_foco(&self) {
        self.tomar_foco();
        // SAFETY: move o cursor para o fim do texto e garante visibilidade.
        unsafe {
            let fim = GetWindowTextLengthW(self.edit).max(0) as u32;
            self.definir_selecao(fim, fim);
            SendMessageW(self.edit, EM_SCROLLCARET, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }

    fn devolver_foco(&self) {
        if let Some(anterior) = self.anterior.get()
            && self.tem_foco()
        {
            trazer_para_frente(anterior);
        }
    }

    fn esconder(&self) {
        if !self.visivel.get() {
            return;
        }
        self.devolver_foco();
        // SAFETY: esconde a janela popup desta thread.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.visivel.set(false);
        self.opaco.set(false);
    }

    fn apertar(&self, msg: u32, ponto_tela: POINT, wparam: WPARAM, tomar_foco: bool) {
        let Some(caixa) = self.caixa.get() else {
            return;
        };
        if tomar_foco {
            self.tomar_foco();
        }
        let rel_x = ponto_tela.x - caixa.x;
        let rel_y = ponto_tela.y - caixa.y - self.dy_texto.get();
        let lparam = LPARAM(((rel_y & 0xFFFF) << 16 | (rel_x & 0xFFFF)) as isize);
        // SAFETY: encaminha o evento de mouse em coordenadas locais para o `EDIT` desta thread.
        unsafe {
            SendMessageW(self.edit, msg, Some(wparam), Some(lparam));
        }
    }

    fn definir_nome_leitor(&self, nome: &'static str) {
        if self.nome_leitor.replace(nome) != nome {
            let nomeador = self.nomeador.borrow().clone();
            if let Some(nomeador) = nomeador {
                self.nomear(&nomeador);
            }
        }
    }

    /// `WM_GETOBJECT`: um leitor chegou ao campo. O nome entra antes de o `EDIT` responder.
    fn ao_getobject(&self) {
        if self.nome_leitor.get().is_empty() || self.nomeador.borrow().is_some() {
            return;
        }
        // SAFETY: serviço do próprio processo, criado na thread da janela.
        let criado = unsafe {
            CoCreateInstance::<_, IAccPropServices>(
                &CLSID_AccPropServices,
                None,
                CLSCTX_INPROC_SERVER,
            )
        };
        if let Ok(nomeador) = criado {
            *self.nomeador.borrow_mut() = Some(nomeador.clone());
            self.nomear(&nomeador);
        }
    }

    fn nomear(&self, nomeador: &IAccPropServices) {
        let nome = HSTRING::from(self.nome_leitor.get());
        // SAFETY: `edit` pertence a esta thread e `nome` vive durante a chamada.
        let _ = unsafe {
            nomeador.SetHwndPropStr(
                self.edit,
                OBJID_CLIENT.0 as u32,
                CHILDID_SELF,
                PROPID_ACC_NAME,
                &nome,
            )
        };
    }

    fn limpar_nome_leitor(&self) {
        let nomeador = self.nomeador.borrow_mut().take();
        if let Some(nomeador) = nomeador {
            // SAFETY: chamado no `Drop`, antes de o `EDIT` ser destruído; janela que já se foi só
            // devolve erro.
            let _ = unsafe {
                nomeador.ClearHwndProps(
                    self.edit,
                    OBJID_CLIENT.0 as u32,
                    CHILDID_SELF,
                    &[PROPID_ACC_NAME],
                )
            };
        }
    }
}

struct ClasseCampo {
    instancia: HINSTANCE,
    registrada: bool,
}

impl ClasseCampo {
    fn garantir(instancia: HINSTANCE) -> Result<Self, Error> {
        let classe = WNDCLASSW {
            hInstance: instancia,
            lpszClassName: CLASSE_CAMPO,
            lpfnWndProc: Some(wndproc_campo),
            ..Default::default()
        };
        // SAFETY: `classe` contém ponteiros válidos (`CLASSE_CAMPO` estático e `wndproc_campo`).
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

impl Drop for ClasseCampo {
    fn drop(&mut self) {
        if self.registrada {
            // SAFETY: desregistra a classe criada por esta instância após destruir a janela.
            let _ = unsafe { UnregisterClassW(CLASSE_CAMPO, Some(self.instancia)) };
        }
    }
}

/// Campo de texto nativo (`EDIT` multilinha) em janela popup própria.
pub struct Campo {
    estado: Box<EstadoCampo>,
    _classe: ClasseCampo,
}

impl Campo {
    /// Cria a janela popup (inicialmente oculta, com alfa 0) e o controle `EDIT` filho.
    pub fn criar(dona: Option<HWND>, dpi: u32, excluir_captura: bool) -> Result<Self, Error> {
        let dpi = if dpi == 0 { DPI_BASE } else { dpi };
        // SAFETY: obtém o handle do módulo do executável atual.
        let instancia: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
        let classe = ClasseCampo::garantir(instancia)?;

        // SAFETY: cria o pincel sólido da cor-chave; liberado no `Drop`.
        let pincel_fundo = unsafe { CreateSolidBrush(COR_CHAVE) };
        if pincel_fundo.is_invalid() {
            return Err(Error::from_thread());
        }

        // SAFETY: cria janela popup layered, topmost e toolwindow, possuída por `dona`.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                CLASSE_CAMPO,
                w!(""),
                WS_POPUP,
                -32000,
                -32000,
                10,
                10,
                dona,
                None,
                Some(instancia),
                None,
            )
        };
        let hwnd = match hwnd {
            Ok(h) => h,
            Err(e) => {
                // SAFETY: libera o pincel criado antes da falha.
                unsafe {
                    let _ = DeleteObject(pincel_fundo.into());
                }
                return Err(e);
            }
        };

        // SAFETY: inicializa cor-chave transparente com alfa 0 e exclusão de captura opcional.
        let init_res = unsafe {
            SetLayeredWindowAttributes(hwnd, COR_CHAVE, 0, LWA_COLORKEY | LWA_ALPHA)?;
            if excluir_captura {
                SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
            }
            CreateWindowExW(
                windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                WS_CHILD
                    | WS_VISIBLE
                    | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                        (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN | ES_LEFT) as u32,
                    ),
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(ID_CONTROLE_EDIT as *mut _)),
                Some(instancia),
                None,
            )
        };
        let edit = match init_res {
            Ok(e) => e,
            Err(err) => {
                // SAFETY: limpa a janela e o pincel em caso de falha na criação do filho.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                    let _ = DeleteObject(pincel_fundo.into());
                }
                return Err(err);
            }
        };

        let (fonte, dy_texto) = criar_fonte_e_deslocamento(edit, dpi);
        // SAFETY: configura fonte, margens zeradas e limite de 1 milhão de caracteres no `EDIT`.
        unsafe {
            SendMessageW(
                edit,
                WM_SETFONT,
                Some(WPARAM(fonte.0 as usize)),
                Some(LPARAM(0)),
            );
            SendMessageW(
                edit,
                EM_SETMARGINS,
                Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)),
                Some(LPARAM(0)),
            );
            SendMessageW(
                edit,
                EM_LIMITTEXT,
                Some(WPARAM(LIMITE_TEXTO_CAMPO)),
                Some(LPARAM(0)),
            );
        }

        let estado = Box::new(EstadoCampo {
            hwnd,
            edit,
            edit_proc_original: Cell::new(0),
            pincel_fundo,
            fonte: Cell::new(fonte),
            cursor: Cell::new(HBITMAP::default()),
            dpi: Cell::new(dpi),
            dy_texto: Cell::new(dy_texto),
            caixa: Cell::new(None),
            visivel: Cell::new(false),
            opaco: Cell::new(false),
            anterior: Cell::new(None),
            compondo_ime: Cell::new(false),
            suprimir_change: Cell::new(false),
            ultimo_aviso: Cell::new(Some((false, 1))),
            fila: RefCell::new(VecDeque::new()),
            emitindo: Cell::new(false),
            on_evento: RefCell::new(None),
            nome_leitor: Cell::new(""),
            nomeador: RefCell::new(None),
        });

        let ptr: *const EstadoCampo = &*estado;
        // SAFETY: `estado` tem endereço estável em `Box` até `Campo::drop`, onde os ponteiros
        // e a subclasse são restaurados antes da destruição das janelas.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
            SetWindowLongPtrW(edit, GWLP_USERDATA, ptr as isize);
            let anterior = SetWindowLongPtrW(
                edit,
                GWLP_WNDPROC,
                wndproc_edit as *const () as usize as isize,
            );
            estado.edit_proc_original.set(anterior);
        }

        Ok(Self {
            estado,
            _classe: classe,
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.estado.hwnd
    }

    pub fn hwnd_edit(&self) -> HWND {
        self.estado.edit
    }

    pub fn ao_evento(&self, cb: impl FnMut(EventoCampo) + 'static) {
        if let Ok(mut slot) = self.estado.on_evento.try_borrow_mut() {
            *slot = Some(Box::new(cb));
        }
    }

    pub(crate) fn limpar_callback(&self) {
        if let Ok(mut slot) = self.estado.on_evento.try_borrow_mut() {
            *slot = None;
        }
    }

    pub fn texto(&self) -> String {
        self.estado.texto()
    }

    pub fn definir_texto(&self, valor: &str) {
        self.estado.definir_texto(valor);
    }

    pub fn limpar(&self) {
        self.estado.limpar();
    }

    pub fn linhas(&self) -> usize {
        self.estado.linhas()
    }

    pub fn selecao(&self) -> (u32, u32) {
        self.estado.selecao()
    }

    pub fn definir_selecao(&self, inicio: u32, fim: u32) {
        self.estado.definir_selecao(inicio, fim);
    }

    pub fn posicionar(&self, caixa: RetanguloPx, opaco: bool) {
        self.estado.posicionar(caixa, opaco);
    }

    pub fn caixa(&self) -> Option<RetanguloPx> {
        self.estado.caixa.get()
    }

    pub fn esta_visivel(&self) -> bool {
        self.estado.visivel.get()
    }

    pub fn esta_opaco(&self) -> bool {
        self.estado.opaco.get()
    }

    pub fn atualizar_escala(&self, dpi: u32) {
        self.estado.atualizar_escala(dpi);
    }

    pub fn definir_excluir_captura(&self, excluir: bool) {
        let afinidade = if excluir {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        // SAFETY: `self.estado.hwnd` pertence a esta thread.
        unsafe {
            let _ = SetWindowDisplayAffinity(self.estado.hwnd, afinidade);
        }
    }

    pub fn pedir_foco(&self) {
        self.estado.pedir_foco();
    }

    pub fn devolver_foco(&self) {
        self.estado.devolver_foco();
    }

    pub fn tem_foco(&self) -> bool {
        self.estado.tem_foco()
    }

    pub fn esconder(&self) {
        self.estado.esconder();
    }

    /// Como o leitor de tela chama o campo.
    pub fn definir_nome_leitor(&self, nome: &'static str) {
        self.estado.definir_nome_leitor(nome);
    }

    /// Entrega ao `EDIT` um aperto (`WM_LBUTTONDOWN` ou `WM_LBUTTONDBLCLK`) que atravessou o fundo.
    pub fn apertar(&self, msg: u32, ponto_tela: POINT, wparam: WPARAM, tomar_foco: bool) {
        self.estado.apertar(msg, ponto_tela, wparam, tomar_foco);
    }

    /// Processa uma tecla com modificadores explícitos (caminho usado por testes sem teclado real).
    /// Devolve `true` se o campo consumiu a tecla.
    pub fn tecla_com_modificadores(&self, vk: u32, mods: Modificadores) -> bool {
        self.estado.tratar_tecla_down(vk, mods)
    }

    /// Primeira linha visível do controle `EDIT` (0 quando não está rolado).
    pub fn primeira_linha_visivel(&self) -> i32 {
        // SAFETY: `self.estado.edit` pertence a esta thread.
        unsafe {
            SendMessageW(
                self.estado.edit,
                EM_GETFIRSTVISIBLELINE,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            )
            .0 as i32
        }
    }

    /// Quantidade bruta de linhas no `EDIT` (sem limitar a `MAX_LINES`).
    pub fn linhas_totais(&self) -> usize {
        // SAFETY: `self.estado.edit` pertence a esta thread.
        let n = unsafe {
            SendMessageW(
                self.estado.edit,
                EM_GETLINECOUNT,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            )
        }
        .0;
        n.max(1) as usize
    }
}

impl Drop for Campo {
    fn drop(&mut self) {
        self.estado.esconder();
        self.estado.limpar_nome_leitor();
        // SAFETY: restaura a subclasse e zera `GWLP_USERDATA` antes de destruir a janela e
        // liberar os recursos GDI (fonte e pincel).
        unsafe {
            let orig = self.estado.edit_proc_original.replace(0);
            if IsWindow(Some(self.estado.edit)).as_bool() {
                if orig != 0 {
                    SetWindowLongPtrW(self.estado.edit, GWLP_WNDPROC, orig);
                }
                SetWindowLongPtrW(self.estado.edit, GWLP_USERDATA, 0);
            }
            if IsWindow(Some(self.estado.hwnd)).as_bool() {
                SetWindowLongPtrW(self.estado.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.estado.hwnd);
            }
            let fonte = self.estado.fonte.replace(HFONT::default());
            if !fonte.is_invalid() {
                let _ = DeleteObject(fonte.into());
            }
            let cursor = self.estado.cursor.replace(HBITMAP::default());
            if !cursor.is_invalid() {
                let _ = DeleteObject(cursor.into());
            }
            if !self.estado.pincel_fundo.is_invalid() {
                let _ = DeleteObject(self.estado.pincel_fundo.into());
            }
        }
    }
}

fn criar_fonte_e_deslocamento(edit: HWND, dpi: u32) -> (HFONT, i32) {
    let scale = dpi as f32 / DPI_BASE as f32;
    let lf_height = -(ENTRY_FONT_PX * scale).round() as i32;
    let mut lf = LOGFONTW {
        lfHeight: lf_height,
        lfWeight: FW_NORMAL.0 as i32,
        lfCharSet: DEFAULT_CHARSET,
        lfOutPrecision: OUT_DEFAULT_PRECIS,
        lfClipPrecision: CLIP_DEFAULT_PRECIS,
        lfQuality: ANTIALIASED_QUALITY,
        lfPitchAndFamily: DEFAULT_PITCH.0 | FF_DONTCARE.0,
        ..Default::default()
    };
    for (i, ch) in ENTRY_FONT_FAMILY
        .encode_utf16()
        .take(lf.lfFaceName.len() - 1)
        .enumerate()
    {
        lf.lfFaceName[i] = ch;
    }
    // SAFETY: cria fonte GDI com `ANTIALIASED_QUALITY` (cinza, sem ClearType) e mede `tmAscent`
    // para alinhar a linha de base da 1ª linha exatamente com o texto de apoio da cena.
    unsafe {
        let hfont = CreateFontIndirectW(&lf);
        let mut dy = 0;
        if !hfont.is_invalid() {
            let hdc = GetDC(Some(edit));
            if !hdc.is_invalid() {
                let anterior = SelectObject(hdc, hfont.into());
                let mut tm = TEXTMETRICW::default();
                if GetTextMetricsW(hdc, &mut tm).as_bool() {
                    // A mesma linha de base do texto da cena, a partir do topo de `Area::Entry`.
                    let alvo_base = ((ENTRY_LINE * 0.5) * scale
                        + (ENTRY_FONT_PX * scale * 0.7).round() * 0.5)
                        .round() as i32;
                    dy = alvo_base - tm.tmAscent;
                }
                SelectObject(hdc, anterior);
                let _ = ReleaseDC(Some(edit), hdc);
            }
        }
        (hfont, dy)
    }
}

fn eh_do_nosso_processo(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    // SAFETY: consulta o PID do dono da janela e compara com o processo atual.
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

/// Equivalente a `System.focus` de `noclip.py`: traz `hwnd` para a frente e confirma.
fn trazer_para_frente(hwnd: HWND) -> bool {
    // SAFETY: manipula foco de janelas válidas usando `SetForegroundWindow` e `AttachThreadInput`.
    unsafe {
        if hwnd.is_invalid() || !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        if GetForegroundWindow() == hwnd {
            return true;
        }
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() != hwnd {
            let frente = GetForegroundWindow();
            let deles = if !frente.is_invalid() {
                GetWindowThreadProcessId(frente, None)
            } else {
                0
            };
            let nossa = GetCurrentThreadId();
            if deles != 0 && deles != nossa && AttachThreadInput(nossa, deles, true).as_bool() {
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
                let _ = AttachThreadInput(nossa, deles, false);
            }
        }
        GetForegroundWindow() == hwnd
    }
}

/// Retorna o caractere Unicode imediatamente antes de `pos` (em unidades UTF-16) e a nova posição.
fn char_anterior_utf16(buf: &[u16], pos: usize) -> Option<(char, usize)> {
    if pos == 0 {
        return None;
    }
    let u = buf[pos - 1];
    if (0xDC00..=0xDFFF).contains(&u) && pos >= 2 {
        let hi = buf[pos - 2];
        if (0xD800..=0xDBFF).contains(&hi) {
            let cp = 0x10000 + ((u32::from(hi - 0xD800) << 10) | u32::from(u - 0xDC00));
            return char::from_u32(cp).map(|c| (c, pos - 2));
        }
    }
    char::from_u32(u32::from(u)).map(|c| (c, pos - 1))
}

fn eh_espaco_horizontal(c: char) -> bool {
    c == ' ' || c == '\t'
}

fn eh_caractere_palavra(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Calcula o início do trecho a apagar em Ctrl+Backspace (em índices UTF-16).
fn recuar_palavra_utf16(buf: &[u16], mut pos: usize) -> usize {
    if pos == 0 {
        return 0;
    }
    if pos >= 2 && buf[pos - 2] == u16::from(b'\r') && buf[pos - 1] == u16::from(b'\n') {
        return pos - 2;
    }
    if buf[pos - 1] == u16::from(b'\n') || buf[pos - 1] == u16::from(b'\r') {
        return pos - 1;
    }
    while let Some((c, prox)) = char_anterior_utf16(buf, pos) {
        if eh_espaco_horizontal(c) {
            pos = prox;
        } else {
            break;
        }
    }
    let Some((c, prox)) = char_anterior_utf16(buf, pos) else {
        return pos;
    };
    if c == '\n' || c == '\r' {
        return pos;
    }
    if eh_caractere_palavra(c) {
        pos = prox;
        while let Some((ch, p)) = char_anterior_utf16(buf, pos) {
            if eh_caractere_palavra(ch) {
                pos = p;
            } else {
                break;
            }
        }
    } else {
        pos = prox;
        while let Some((ch, p)) = char_anterior_utf16(buf, pos) {
            if !eh_caractere_palavra(ch) && !eh_espaco_horizontal(ch) && ch != '\n' && ch != '\r' {
                pos = p;
            } else {
                break;
            }
        }
    }
    pos
}

unsafe fn obter_estado<'a>(hwnd: HWND) -> Option<&'a EstadoCampo> {
    // SAFETY: lê o ponteiro armazenado em `GWLP_USERDATA` desta janela.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const EstadoCampo;
    if ptr.is_null() {
        None
    } else {
        // SAFETY: enquanto `GWLP_USERDATA != 0`, o `Box<EstadoCampo>` está vivo nesta thread.
        Some(unsafe { &*ptr })
    }
}

extern "system" fn wndproc_campo(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: estamos na thread da janela; `obter_estado` devolve `None` após `Drop`.
    if let Some(est) = unsafe { obter_estado(hwnd) } {
        match msg {
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
                // SAFETY: `hdc` foi fornecido pelo Windows para pintar o controle filho.
                unsafe {
                    SetTextColor(hdc, COR_TEXTO);
                    SetBkColor(hdc, COR_CHAVE);
                }
                return LRESULT(est.pincel_fundo.0 as isize);
            }
            WM_ERASEBKGND => {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut _);
                let mut rc = RECT::default();
                // SAFETY: preenche o fundo da janela popup com a cor-chave transparente.
                unsafe {
                    if GetClientRect(hwnd, &mut rc).is_ok() {
                        FillRect(hdc, &rc, est.pincel_fundo);
                        return LRESULT(1);
                    }
                }
            }
            // Clique direto numa letra: o Windows ativa o campo sem passar por `tomar_foco`.
            WM_MOUSEACTIVATE => est.lembrar_anterior(),
            WM_COMMAND => {
                let codigo = ((wparam.0 >> 16) & 0xFFFF) as u32;
                if codigo == EN_CHANGE && !est.suprimir_change.get() {
                    est.verificar_mudanca();
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    // SAFETY: repassa mensagens não tratadas ao procedimento padrão do Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

extern "system" fn wndproc_edit(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: estamos na thread do `EDIT`; `obter_estado` devolve `None` após `Drop`.
    let Some(est) = (unsafe { obter_estado(hwnd) }) else {
        // SAFETY: fallback padrão caso já esteja em destruição.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };

    match msg {
        WM_GETOBJECT => est.ao_getobject(),
        WM_IME_STARTCOMPOSITION => {
            est.compondo_ime.set(true);
        }
        WM_IME_ENDCOMPOSITION => {
            est.compondo_ime.set(false);
        }
        WM_KEYDOWN => {
            if est.tratar_tecla_down(wparam.0 as u32, Modificadores::atuais()) {
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            // Evita bipe do Windows e caracteres de controle (Ctrl+A=0x01, Ctrl+Enter=0x0A,
            // Enter=0x0D, Esc=0x1B, Ctrl+Backspace=0x7F).
            if matches!(wparam.0, 0x01 | 0x0A | 0x0D | 0x1B | 0x7F) {
                return LRESULT(0);
            }
        }
        _ => {}
    }

    let orig = est.edit_proc_original.get();
    if orig != 0 {
        // SAFETY: `orig` é o `WNDPROC` original do controle `EDIT` devolvido por `SetWindowLongPtrW`.
        let proc: WNDPROC = unsafe { mem::transmute(orig) };
        // SAFETY: repassa a mensagem ao procedimento original do `EDIT`.
        let resposta = unsafe { CallWindowProcW(proc, hwnd, msg, wparam, lparam) };
        // É ao ganhar o foco que o `EDIT` cria o cursor dele.
        if msg == WM_SETFOCUS {
            est.vestir_cursor();
        }
        resposta
    } else {
        // SAFETY: fallback se o procedimento original não estiver disponível.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}
