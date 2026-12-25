#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use noclip_core::contrato::{Axis, DiagError};
use noclip_win::entrada::{
    Entrada, EventoEntrada, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, Passagem, Presas,
    SistemaEntrada, TipoClique, soltar_presas, soltar_presas_com,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW,
    IsWindowVisible, SW_SHOWNA, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

struct FakeSistema {
    cursor: (i32, i32),
    virtual_screen: (i32, i32, i32, i32),
    foreground: isize,
    foreground_seq: Vec<isize>,
    fg_idx: usize,
    tempo: f64,
    parcial_na_chamada: Option<(usize, usize)>,
    chamadas_enviar: usize,
    envios: Vec<Vec<EventoEntrada>>,
    desviar_cursor_no_sleep: Option<(usize, (i32, i32))>,
    sleeps: usize,
}

impl FakeSistema {
    fn new() -> Self {
        Self {
            cursor: (100, 100),
            virtual_screen: (-1920, 0, 3840, 1080),
            foreground: 1001,
            foreground_seq: Vec::new(),
            fg_idx: 0,
            tempo: 0.0,
            parcial_na_chamada: None,
            chamadas_enviar: 0,
            envios: Vec::new(),
            desviar_cursor_no_sleep: None,
            sleeps: 0,
        }
    }

    /// Verifica se todos os botões, teclas vk e caracteres unicode enviados foram soltos.
    fn verificar_tudo_solto(&self) {
        let mut botoes: HashMap<&'static str, i32> = HashMap::new();
        let mut teclas: HashMap<u16, i32> = HashMap::new();
        let mut unicode: HashMap<u16, i32> = HashMap::new();

        for lote in &self.envios {
            for &ev in lote {
                match ev {
                    EventoEntrada::Mouse { flags, .. } => {
                        if (flags & MOUSEEVENTF_LEFTDOWN) != 0 {
                            *botoes.entry("left").or_insert(0) += 1;
                        }
                        if (flags & MOUSEEVENTF_LEFTUP) != 0 {
                            let e = botoes.entry("left").or_insert(0);
                            if *e > 0 {
                                *e -= 1;
                            }
                        }
                        if (flags & MOUSEEVENTF_RIGHTDOWN) != 0 {
                            *botoes.entry("right").or_insert(0) += 1;
                        }
                        if (flags & MOUSEEVENTF_RIGHTUP) != 0 {
                            let e = botoes.entry("right").or_insert(0);
                            if *e > 0 {
                                *e -= 1;
                            }
                        }
                    }
                    EventoEntrada::Tecla { vk, scan, flags } => {
                        if (flags & KEYEVENTF_UNICODE) != 0 {
                            if (flags & KEYEVENTF_KEYUP) == 0 {
                                *unicode.entry(scan).or_insert(0) += 1;
                            } else {
                                let e = unicode.entry(scan).or_insert(0);
                                if *e > 0 {
                                    *e -= 1;
                                }
                            }
                        } else if vk != 0 {
                            if (flags & KEYEVENTF_KEYUP) == 0 {
                                *teclas.entry(vk).or_insert(0) += 1;
                            } else {
                                let e = teclas.entry(vk).or_insert(0);
                                if *e > 0 {
                                    *e -= 1;
                                }
                            }
                        }
                    }
                }
            }
        }

        for (b, c) in botoes {
            assert_eq!(c, 0, "botão {b} ficou preso");
        }
        for (vk, c) in teclas {
            assert_eq!(c, 0, "tecla vk={vk} ficou presa");
        }
        for (u, c) in unicode {
            assert_eq!(c, 0, "unicode scan=0x{u:04X} ficou preso");
        }
    }
}

impl SistemaEntrada for FakeSistema {
    fn ler_cursor(&mut self) -> Option<(i32, i32)> {
        Some(self.cursor)
    }

    fn por_cursor(&mut self, x: i32, y: i32) -> bool {
        self.cursor = (x, y);
        true
    }

    fn enviar(&mut self, eventos: &[EventoEntrada]) -> usize {
        let idx = self.chamadas_enviar;
        self.chamadas_enviar += 1;
        let aceitos = match self.parcial_na_chamada {
            Some((alvo, n)) if alvo == idx => n.min(eventos.len()),
            _ => eventos.len(),
        };
        self.envios.push(eventos[..aceitos].to_vec());
        aceitos
    }

    fn janela_primeiro_plano(&mut self) -> isize {
        if !self.foreground_seq.is_empty() {
            let v = self.foreground_seq[self.fg_idx.min(self.foreground_seq.len() - 1)];
            self.fg_idx += 1;
            return v;
        }
        self.foreground
    }

    fn tela_virtual(&mut self) -> (i32, i32, i32, i32) {
        self.virtual_screen
    }

    fn agora(&mut self) -> f64 {
        self.tempo
    }

    fn dormir(&mut self, segundos: f64) {
        self.tempo += segundos;
        self.sleeps += 1;
        if let Some((alvo, pos)) = self.desviar_cursor_no_sleep
            && self.sleeps == alvo
        {
            self.cursor = pos;
        }
    }

    fn anotar_injetado(&mut self, _x: i32, _y: i32) {}
}

type AcaoTeste = fn(
    &mut Entrada<FakeSistema>,
    &mut dyn FnMut() -> Result<(), DiagError>,
) -> Result<(), DiagError>;

#[test]
fn guard_falhando_em_cada_ponto_deixa_tudo_solto() {
    let acoes: Vec<(&str, AcaoTeste)> = vec![
        ("click", |e, g| {
            e.click_at(300, 300, TipoClique::Click, 50, Some(g), None, None)
        }),
        ("double", |e, g| {
            e.click_at(300, 300, TipoClique::Double, 50, Some(g), None, None)
        }),
        ("right", |e, g| {
            e.click_at(300, 300, TipoClique::Right, 50, Some(g), None, None)
        }),
        ("hover", |e, g| {
            e.click_at(300, 300, TipoClique::Hover, 50, Some(g), None, None)
        }),
        ("drag", |e, g| {
            e.drag_between((150, 150), (400, 350), 50, Some(g), None)
        }),
        ("scroll", |e, g| {
            e.scroll_at(300, 300, -3, Axis::Vertical, 50, Some(g), None)
        }),
        ("type", |e, g| {
            e.type_text(
                "linha1\nlinha2 com mais de dezesseis chars",
                true,
                true,
                Some(g),
            )
        }),
        ("key", |e, g| e.press_key("enter", Some(g))),
        ("hotkey", |e, g| e.press_hotkey("ctrl+shift+t", Some(g))),
    ];

    for (nome, acao) in acoes {
        // Primeiro descobre quantas vezes o guard é chamado nessa ação.
        let mut total_chamadas = 0usize;
        let mut ent = Entrada::com_sistema(FakeSistema::new());
        let mut contar = || -> Result<(), DiagError> {
            total_chamadas += 1;
            Ok(())
        };
        acao(&mut ent, &mut contar).expect("execução limpa deveria passar");
        assert!(total_chamadas > 0, "{nome} deveria chamar guard");
        assert!(!ent.presas().tem_alguma(), "{nome} deixou algo preso");
        ent.sistema().verificar_tudo_solto();

        // Agora faz o guard falhar em cada chamada 1..=total_chamadas.
        for falhar_em in 1..=total_chamadas {
            let mut ent = Entrada::com_sistema(FakeSistema::new());
            let mut n = 0usize;
            let mut g = || -> Result<(), DiagError> {
                n += 1;
                if n == falhar_em {
                    Err(DiagError::new("NOCLIP-E01", "cancel", "Interrompido."))
                } else {
                    Ok(())
                }
            };
            let err = acao(&mut ent, &mut g).expect_err("deveria falhar no guard");
            assert_eq!(err.code, "NOCLIP-E01", "{nome} ponto {falhar_em}");
            assert!(
                !ent.presas().tem_alguma(),
                "{nome} ponto {falhar_em} deixou presas"
            );
            ent.sistema().verificar_tudo_solto();
        }
    }
}

#[test]
fn envio_parcial_em_cada_posicao_solta_o_que_entrou() {
    // 1. Clique (2 eventos: down, up): aceitar 0 ou 1
    for aceitos in 0..2 {
        let mut sis = FakeSistema::new();
        sis.parcial_na_chamada = Some((0, aceitos));
        let mut ent = Entrada::com_sistema(sis);
        let err = ent
            .click_at(200, 200, TipoClique::Click, 0, None, None, None)
            .expect_err("envio parcial deve dar NOCLIP-E08");
        assert_eq!(err.code, "NOCLIP-E08");
        assert!(!ent.presas().tem_alguma());
        ent.sistema().verificar_tudo_solto();
    }

    // 2. Clique direito (2 eventos)
    for aceitos in 0..2 {
        let mut sis = FakeSistema::new();
        sis.parcial_na_chamada = Some((0, aceitos));
        let mut ent = Entrada::com_sistema(sis);
        let err = ent
            .click_at(200, 200, TipoClique::Right, 0, None, None, None)
            .expect_err("envio parcial deve dar NOCLIP-E08");
        assert_eq!(err.code, "NOCLIP-E08");
        assert!(!ent.presas().tem_alguma());
        ent.sistema().verificar_tudo_solto();
    }

    // 3. Hotkey ctrl+shift+a: 3 chamadas de enviar (ctrl down, shift down, [a down, a up])
    for chamada in 0..3 {
        let max_ev = if chamada < 2 { 1 } else { 2 };
        for aceitos in 0..max_ev {
            let mut sis = FakeSistema::new();
            sis.parcial_na_chamada = Some((chamada, aceitos));
            let mut ent = Entrada::com_sistema(sis);
            let err = ent
                .press_hotkey("ctrl+shift+a", None)
                .expect_err("envio parcial deve dar NOCLIP-E08");
            assert_eq!(err.code, "NOCLIP-E08");
            assert!(!ent.presas().tem_alguma());
            ent.sistema().verificar_tudo_solto();
        }
    }

    // 4. type_text com unicode (3 chars = 6 eventos): aceitar 0..6
    for aceitos in 0..6 {
        let mut sis = FakeSistema::new();
        sis.parcial_na_chamada = Some((0, aceitos));
        let mut ent = Entrada::com_sistema(sis);
        let err = ent
            .type_text("Aé😀", false, false, None)
            .expect_err("envio parcial unicode deve dar NOCLIP-E08");
        assert_eq!(err.code, "NOCLIP-E08");
        assert!(!ent.presas().tem_alguma());
        ent.sistema().verificar_tudo_solto();
    }

    // 5. Shift+Enter (3 eventos: shift down, enter down, enter up): aceitar 0..3
    for aceitos in 0..3 {
        let mut sis = FakeSistema::new();
        sis.parcial_na_chamada = Some((1, aceitos)); // chamada 0 é "a", chamada 1 é Shift+Enter
        let mut ent = Entrada::com_sistema(sis);
        let err = ent
            .type_text("a\nb", false, false, None)
            .expect_err("envio parcial Shift+Enter deve dar NOCLIP-E08");
        assert_eq!(err.code, "NOCLIP-E08");
        assert!(!ent.presas().tem_alguma());
        ent.sistema().verificar_tudo_solto();
    }
}

#[test]
fn foco_que_muda_no_meio_do_texto_para_com_e03() {
    let mut sis = FakeSistema::new();
    // 1a leitura: root=1001, checkpoint inicial=1001, 1o bloco=1001, 2o bloco=2002 (mudou!)
    sis.foreground_seq = vec![1001, 1001, 1001, 2002];
    let mut ent = Entrada::com_sistema(sis);
    let err = ent
        .type_text("0123456789abcdefSEGUNDO_BLOCO", false, false, None)
        .expect_err("mudança de foco deve falhar");
    assert_eq!(err.code, "NOCLIP-E03");
    assert_eq!(err.stage, "focus");
    assert_eq!(ent.sistema().envios.len(), 1);
    assert!(!err.message.contains("SEGUNDO_BLOCO"));
}

#[test]
fn ponto_fora_da_tela_retorna_e04() {
    let mut ent = Entrada::com_sistema(FakeSistema::new());
    let err = ent
        .click_at(-2000, 100, TipoClique::Click, 0, None, None, None)
        .expect_err("fora da tela");
    assert_eq!(err.code, "NOCLIP-E04");
    assert_eq!(err.stage, "geometry");

    // Coordenada negativa dentro do monitor esquerdo (-1920..1920) é aceita.
    ent.click_at(-500, 100, TipoClique::Click, 0, None, None, None)
        .expect("monitor esquerdo deveria ser aceito");
}

#[test]
fn cursor_que_saiu_do_lugar_antes_do_clique_retorna_e05() {
    let mut sis = FakeSistema::new();
    // No sleep(0.02) do arrive, cursor desvia 10px.
    sis.desviar_cursor_no_sleep = Some((1, (210, 200)));
    let mut ent = Entrada::com_sistema(sis);
    let err = ent
        .click_at(200, 200, TipoClique::Click, 0, None, None, None)
        .expect_err("cursor desviado deve dar NOCLIP-E05");
    assert_eq!(err.code, "NOCLIP-E05");
    assert_eq!(err.stage, "override");
    assert!(ent.sistema().envios.is_empty());
}

#[test]
fn type_text_emoji_acento_e_quebras_em_blocos_de_16_caracteres() {
    let mut ent = Entrada::com_sistema(FakeSistema::new());
    // 17 emojis: deve quebrar em 16 chars (32 unidades UTF-16 = 64 eventos) + 1 char (4 eventos)
    let texto = format!("{}😀\r\nOlá çãõ\rfim", "😀".repeat(16));
    ent.type_text(&texto, false, false, None)
        .expect("type_text falhou");

    let envios = &ent.sistema().envios;
    // Esperado:
    // 0: 16 emojis -> 64 eventos
    // 1: 1 emoji -> 4 eventos
    // 2: Shift+Enter (3 eventos)
    // 3: Release Shift (1 evento)
    // 4: "Olá çãõ" (7 chars -> 14 eventos)
    // 5: Shift+Enter (3 eventos)
    // 6: Release Shift (1 evento)
    // 7: "fim" (3 chars -> 6 eventos)
    assert_eq!(envios.len(), 8);
    assert_eq!(envios[0].len(), 64);
    assert_eq!(envios[1].len(), 4);
    assert_eq!(envios[4].len(), 14);
    assert_eq!(envios[7].len(), 6);
    ent.sistema().verificar_tudo_solto();
}

#[test]
fn debug_dos_eventos_nao_mostra_o_texto() {
    let letra = EventoEntrada::tecla(0, u16::from(b'K'), KEYEVENTF_UNICODE);
    assert_eq!(format!("{letra:?}"), "Tecla(0x0, 0x4)");
}

#[test]
fn soltar_presas_duas_vezes_e_idempotente() {
    // 1. Testa a lógica atômica com remetente falso (nunca chama SendInput real).
    let presas = Presas::nova();
    presas.marcar_botao(1); // esquerdo
    presas.marcar_tecla(0x11); // ctrl
    presas.marcar_tecla(0x2E); // delete (extended)

    let mut enviados = Vec::new();
    soltar_presas_com(&presas, |ev| enviados.extend_from_slice(ev));
    assert_eq!(enviados.len(), 3);
    assert!(!presas.tem_alguma());

    // Segunda chamada não envia nada.
    let mut segunda = Vec::new();
    soltar_presas_com(&presas, |ev| segunda.extend_from_slice(ev));
    assert!(segunda.is_empty());

    // 2. Chama a função pública real duas vezes com PRESAS_REAIS vazio (0 chamadas a SendInput).
    soltar_presas();
    soltar_presas();
}

fn criar_janela_fora_da_tela(ex_style: WINDOW_EX_STYLE) -> HWND {
    let classe: Vec<u16> = "STATIC\0".encode_utf16().collect();
    // SAFETY: `GetModuleHandleW(None)` retorna o módulo do processo atual.
    let hinst = unsafe { GetModuleHandleW(None) }.expect("GetModuleHandleW");
    // SAFETY: janela própria `STATIC` fora da tela (`x = -20000`), sem ativar.
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            PCWSTR(classe.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(WS_POPUP.0),
            -20000,
            -20000,
            40,
            40,
            None,
            None,
            Some(hinst.into()),
            None,
        )
    }
    .expect("CreateWindowExW");
    // SAFETY: `SW_SHOWNA` exibe sem ativar nem mudar o foco.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNA) };
    hwnd
}

#[test]
fn passagem_restaura_estilo_e_visibilidade_sem_mudar_foco() {
    // SAFETY: leitura do primeiro plano atual.
    let foco_antes = unsafe { GetForegroundWindow() };

    let h_camada = criar_janela_fora_da_tela(WS_EX_LAYERED);
    let h_ja_transp = criar_janela_fora_da_tela(WS_EX_LAYERED | WS_EX_TRANSPARENT);
    let h_comum = criar_janela_fora_da_tela(WINDOW_EX_STYLE(0));
    let h_destruida = criar_janela_fora_da_tela(WS_EX_LAYERED);

    let raw_hwnds = [
        h_camada.0 as isize,
        h_ja_transp.0 as isize,
        h_comum.0 as isize,
        h_destruida.0 as isize,
        0,
        foco_antes.0 as isize, // janela de outro processo: deve ser ignorada
    ];

    {
        let _passagem = Passagem::abrir(&raw_hwnds);

        // SAFETY: janelas criadas acima neste teste.
        let s_camada = unsafe { GetWindowLongPtrW(h_camada, GWL_EXSTYLE) };
        assert_ne!(s_camada & WS_EX_TRANSPARENT.0 as isize, 0);

        // SAFETY: janela comum foi ocultada durante a passagem.
        assert!(!unsafe { IsWindowVisible(h_comum) }.as_bool());

        // Destrói uma janela no meio da passagem para garantir que Drop não falha.
        // SAFETY: `h_destruida` pertence a este teste.
        let _ = unsafe { DestroyWindow(h_destruida) };
    }

    // Depois do Drop: estilos e visibilidade restaurados.
    // SAFETY: janelas ainda vivas pertencem a este teste.
    let s_camada = unsafe { GetWindowLongPtrW(h_camada, GWL_EXSTYLE) };
    assert_eq!(s_camada & WS_EX_TRANSPARENT.0 as isize, 0);

    // A que já tinha WS_EX_TRANSPARENT mantém o bit!
    // SAFETY: `h_ja_transp` pertence a este teste.
    let s_ja_transp = unsafe { GetWindowLongPtrW(h_ja_transp, GWL_EXSTYLE) };
    assert_ne!(s_ja_transp & WS_EX_TRANSPARENT.0 as isize, 0);

    // SAFETY: `h_comum` deve estar visível de novo.
    assert!(unsafe { IsWindowVisible(h_comum) }.as_bool());

    // SAFETY: leitura do primeiro plano; não pode ter mudado para nenhuma janela nossa.
    let foco_depois = unsafe { GetForegroundWindow() };
    assert_ne!(foco_depois, h_camada);
    assert_ne!(foco_depois, h_ja_transp);
    assert_ne!(foco_depois, h_comum);

    // Limpeza
    // SAFETY: destrói as janelas criadas por este teste.
    let _ = unsafe { DestroyWindow(h_camada) };
    // SAFETY: destrói as janelas criadas por este teste.
    let _ = unsafe { DestroyWindow(h_ja_transp) };
    // SAFETY: destrói as janelas criadas por este teste.
    let _ = unsafe { DestroyWindow(h_comum) };
}

struct SistemaRelogioReal {
    cursor: (i32, i32),
    inicio: Instant,
    passos: usize,
}

impl SistemaEntrada for SistemaRelogioReal {
    fn ler_cursor(&mut self) -> Option<(i32, i32)> {
        Some(self.cursor)
    }

    fn por_cursor(&mut self, x: i32, y: i32) -> bool {
        self.cursor = (x, y);
        self.passos += 1;
        true
    }

    fn enviar(&mut self, eventos: &[EventoEntrada]) -> usize {
        eventos.len()
    }

    fn janela_primeiro_plano(&mut self) -> isize {
        1
    }

    fn tela_virtual(&mut self) -> (i32, i32, i32, i32) {
        (0, 0, 1920, 1080)
    }

    fn agora(&mut self) -> f64 {
        self.inicio.elapsed().as_secs_f64()
    }

    fn dormir(&mut self, segundos: f64) {
        if segundos > 0.0 {
            thread::sleep(Duration::from_secs_f64(segundos));
        }
    }

    fn anotar_injetado(&mut self, _x: i32, _y: i32) {}
}

#[test]
fn glide_com_relogio_real_e_envio_falso_mede_duracao() {
    let mut ent = Entrada::com_sistema(SistemaRelogioReal {
        cursor: (0, 0),
        inicio: Instant::now(),
        passos: 0,
    });
    let t0 = Instant::now();
    ent.glide(800, 0, 110, None, None)
        .expect("glide deveria concluir");
    let dur_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let passos = ent.sistema().passos;
    eprintln!("[glide 800px, 110ms] duracao={dur_ms:.2}ms passos={passos}");
    assert_eq!(ent.sistema().cursor, (800, 0));
    assert!(passos >= 2, "glide deveria ter múltiplos passos");
    assert!(
        dur_ms >= 90.0,
        "glide 110ms terminou rápido demais: {dur_ms:.2}ms"
    );
}
