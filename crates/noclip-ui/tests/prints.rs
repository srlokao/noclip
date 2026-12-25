//! Provas de "Aparecer em prints" (partes 2 e 3) e da janela nativa de diagnóstico (parte 5).
//! Nenhuma entrada real de mouse/teclado ou roubo de foco; janelas ficam visíveis por até 2 s
//! e toda captura `BitBlt` ocorre apenas sobre o fundo opaco criado pelo próprio teste.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod apoio;

use apoio::VigiaFoco;

use std::{
    fs,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use noclip_core::{
    capsula::Machine,
    contrato::{Mode, View},
    diagnostico::{EntradaDiagnostico, Secao, secoes},
    medidas::Medidas,
};
use noclip_ui::{
    diagnostico::JanelaDiagnostico,
    janela::{Capsula, OpcoesCapsula, RetanguloPx},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap,
                CreateCompatibleDC, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject,
                FillRect, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
            },
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{
                GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
                GetProcessHandleCount,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR},
            WindowsAndMessaging::{
                BN_CLICKED, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                GetWindowDisplayAffinity, GetWindowRect, HWND_TOPMOST, MSG, PM_REMOVE,
                PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOSIZE, SendMessageW, SetWindowPos, ShowWindow, TranslateMessage,
                UnregisterClassW, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_COMMAND, WM_KEYDOWN,
                WM_MOUSEWHEEL, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
    core::{Error, PCWSTR, w},
};

fn exclusivo() -> MutexGuard<'static, ()> {
    static UMA: Mutex<()> = Mutex::new(());
    UMA.lock().unwrap_or_else(PoisonError::into_inner)
}

fn bombear() {
    let mut msg = MSG::default();
    // SAFETY: entrega mensagens pendentes desta thread às janelas criadas pelo teste.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn esperar_composicao(ms: u64) {
    let fim = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < fim {
        bombear();
        // SAFETY: aguarda o próximo quadro do DWM.
        let _ = unsafe { DwmFlush() };
        thread::sleep(Duration::from_millis(8));
    }
    bombear();
}

/// Janela opaca de duas cores (ciano à esquerda, magenta à direita) usada como fundo exclusivo.
const CLASSE_FUNDO: PCWSTR = w!("Noclip_Teste_Fundo_Prints");
const COR_ESQ: [u8; 3] = [0x37, 0xA5, 0xE4]; // RGB
const COR_DIR: [u8; 3] = [0xD4, 0x50, 0xAF]; // RGB

struct FundoDuasCores {
    hwnd: HWND,
    instancia: HINSTANCE,
    rect: RetanguloPx,
}

extern "system" fn wndproc_fundo(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
        // SAFETY: pinta metade esquerda com `COR_ESQ` e metade direita com `COR_DIR`.
        unsafe {
            let hdc = windows::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
            let meio = (rc.left + rc.right) / 2;
            let esq = RECT {
                left: rc.left,
                top: rc.top,
                right: meio,
                bottom: rc.bottom,
            };
            let dir = RECT {
                left: meio,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            };
            let b_esq = CreateSolidBrush(COLORREF(
                u32::from(COR_ESQ[0])
                    | (u32::from(COR_ESQ[1]) << 8)
                    | (u32::from(COR_ESQ[2]) << 16),
            ));
            let b_dir = CreateSolidBrush(COLORREF(
                u32::from(COR_DIR[0])
                    | (u32::from(COR_DIR[1]) << 8)
                    | (u32::from(COR_DIR[2]) << 16),
            ));
            FillRect(hdc, &esq, b_esq);
            FillRect(hdc, &dir, b_dir);
            let _ = DeleteObject(b_esq.into());
            let _ = DeleteObject(b_dir.into());
            let _ = windows::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
        }
        return LRESULT(0);
    }
    // SAFETY: procedimento padrão.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

impl FundoDuasCores {
    fn criar(rect: RetanguloPx) -> Self {
        // SAFETY: cria uma janela opaca sem foco para cobrir exclusivamente a área do teste.
        unsafe {
            let instancia: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            let classe = WNDCLASSW {
                hInstance: instancia,
                lpszClassName: CLASSE_FUNDO,
                lpfnWndProc: Some(wndproc_fundo),
                ..Default::default()
            };
            let _ = RegisterClassW(&classe);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASSE_FUNDO,
                w!(""),
                WS_POPUP,
                rect.x,
                rect.y,
                rect.largura,
                rect.altura,
                None,
                None,
                Some(instancia),
                None,
            )
            .expect("criar fundo opaco de teste");
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            Self {
                hwnd,
                instancia,
                rect,
            }
        }
    }
}

impl Drop for FundoDuasCores {
    fn drop(&mut self) {
        // SAFETY: destrói a janela de fundo e desregistra sua classe.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = UnregisterClassW(CLASSE_FUNDO, Some(self.instancia));
        }
    }
}

/// Captura exclusivamente `rect` (que deve estar coberto pelo `FundoDuasCores`) em BGRA top-down.
fn capturar_area_bgra(rect: RetanguloPx) -> Vec<u8> {
    let w = rect.largura;
    let h = rect.altura;
    // SAFETY: lê apenas o retângulo do fundo de teste com `BitBlt` e libera todos os GDI.
    unsafe {
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, w, h);
        let antigo = SelectObject(mem_dc, bmp.into());
        let ok = BitBlt(mem_dc, 0, 0, w, h, Some(screen_dc), rect.x, rect.y, SRCCOPY);
        assert!(ok.is_ok(), "BitBlt falhou");

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let linhas = GetDIBits(
            mem_dc,
            bmp,
            0,
            h as u32,
            Some(buf.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        assert_eq!(linhas, h, "GetDIBits retornou linhas inesperadas");

        SelectObject(mem_dc, antigo);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
        buf
    }
}

fn salvar_bmp_bgra(caminho: &Path, w: i32, h: i32, bgra: &[u8]) {
    let row_bytes = (w * 3) as usize;
    let pad = (4 - (row_bytes % 4)) % 4;
    let img_size = (row_bytes + pad) * (h as usize);
    let file_size = 54 + img_size;

    let mut out = Vec::with_capacity(file_size);
    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes()); // bottom-up
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(img_size as u32).to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    for y in (0..h as usize).rev() {
        for x in 0..w as usize {
            let i = (y * w as usize + x) * 4;
            out.push(bgra[i]);
            out.push(bgra[i + 1]);
            out.push(bgra[i + 2]);
        }
        out.extend(std::iter::repeat_n(0u8, pad));
    }
    fs::write(caminho, out).expect("gravar BMP de prova");
}

fn diferenca_pixels(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| {
            pa[0].abs_diff(pb[0]) > 4 || pa[1].abs_diff(pb[1]) > 4 || pa[2].abs_diff(pb[2]) > 4
        })
        .count()
}

/// O corpo preto da ilha, que nenhuma das duas cores do fundo tem.
fn contem_ilha(img: &[u8]) -> bool {
    let pretos = img
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3].iter().all(|&c| c <= 4))
        .count();
    pretos >= 10_000
}

fn afinidade(hwnd: HWND) -> u32 {
    let mut aff = 0u32;
    // SAFETY: leitura passiva da afinidade da janela criada pelo teste.
    unsafe {
        GetWindowDisplayAffinity(hwnd, &mut aff).expect("GetWindowDisplayAffinity");
    }
    aff
}

fn recursos_processo() -> (u32, u32, u32) {
    // SAFETY: consulta contadores do próprio processo.
    unsafe {
        let proc = GetCurrentProcess();
        let mut handles = 0u32;
        let _ = GetProcessHandleCount(proc, &mut handles);
        let gdi = GetGuiResources(proc, GR_GDIOBJECTS);
        let user = GetGuiResources(proc, GR_USEROBJECTS);
        (handles, gdi, user)
    }
}

fn secoes_ricas() -> Vec<Secao> {
    let m = Medidas::new();
    for (etapa, ms) in [
        ("capture", 14.0),
        ("uia", 32.0),
        ("acp", 412.5),
        ("act", 28.0),
        ("settle", 95.0),
        ("encode", 7.5),
        ("vision", 110.0),
    ] {
        m.record(etapa, ms);
    }
    m.inc("local_hit", 4);
    m.inc("decisions_hit", 2);
    m.inc("gemini_tasks", 3);
    m.inc("gemini_calls", 9);
    m.inc("extra_a", 11);
    m.inc("extra_b", 22);
    m.motivo_ia("complex");

    let uso = vec![
        ("input_tokens".to_owned(), "1842".to_owned()),
        ("output_tokens".to_owned(), "215".to_owned()),
    ];

    let entrada = EntradaDiagnostico {
        conectando: false,
        ocupado: false,
        conectado: true,
        ultimo_passo: "Texto suficientemente longo para quebrar em mais de uma linha dentro dos 340 pixels lógicos da coluna de valor do diagnóstico.",
        modo: Mode::Fazer,
        modelo: "gemini-2.5-flash",
        provedor: "gemini",
        navegacao_rapida: Some("Ativa"),
        imagem: true,
        audio_modelo: true,
        microfone: true,
        destaques: true,
        uia: true,
        captura_rapida: true,
        movimento_reduzido: false,
        uso_ultimo_turno: &uso,
        medidas: m.resumo(),
        atalho: "Ctrl+Alt+M",
        versao: "1.2.3",
        ultima_queda: Some("24/12/2026 15:04, versão 1.2.3, app.rs:120"),
    };
    secoes(&entrada)
}

// =========================================================================== Provas 2 e 3: Prints

#[test]
fn prints_troca_20_vezes_preserva_hwnds_texto_selecao_e_nao_pisca() {
    let _g = exclusivo();
    let foco = VigiaFoco::nova();

    let mut maquina = Machine::default();
    maquina.connected = true;
    maquina.view = View::Entrada;
    maquina.reduced = true;

    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        excluir_captura: true,
        posicao_inicial: Some((700, 0)),
        dpi_forcado: Some(96),
        foco_no_clique_campo: false,
        maquina,
        ..Default::default()
    })
    .expect("criar cápsula");

    // A ilha fica no topo da tela: o fundo do teste cobre a sombra dela também.
    let ilha = capsula.geometria().entrada;
    let fundo = FundoDuasCores::criar(RetanguloPx {
        x: ilha.x - 60,
        y: ilha.y,
        largura: ilha.largura + 120,
        altura: ilha.altura + 60,
    });
    esperar_composicao(80);
    let foto_fundo_puro = capturar_area_bgra(fundo.rect);

    capsula.mostrar();
    capsula.definir_texto_do_campo("texto de teste");
    capsula.campo().definir_selecao(2, 7);
    esperar_composicao(160);

    let hwnd_desenho = capsula.hwnd_desenho();
    let hwnd_entrada = capsula.hwnd_entrada();
    let hwnd_campo = capsula.hwnd_campo();
    let hwnd_edit = capsula.campo().hwnd_edit();

    // 1. Fora dos prints: foto mostra apenas o fundo de duas cores.
    assert_eq!(afinidade(hwnd_desenho), WDA_EXCLUDEFROMCAPTURE.0);
    assert_eq!(afinidade(hwnd_entrada), WDA_EXCLUDEFROMCAPTURE.0);
    assert_eq!(afinidade(hwnd_campo), WDA_EXCLUDEFROMCAPTURE.0);
    let foto_fora = capturar_area_bgra(fundo.rect);
    assert_eq!(
        diferenca_pixels(&foto_fundo_puro, &foto_fora),
        0,
        "fora dos prints a foto deve mostrar apenas o fundo do teste"
    );

    // 2. Aparecendo em prints: a foto mostra a ilha.
    assert!(capsula.definir_excluir_captura(false));
    assert_eq!(afinidade(hwnd_desenho), WDA_NONE.0);
    assert_eq!(afinidade(hwnd_entrada), WDA_NONE.0);
    assert_eq!(afinidade(hwnd_campo), WDA_NONE.0);
    esperar_composicao(80);
    let foto_dentro = capturar_area_bgra(fundo.rect);
    assert!(
        contem_ilha(&foto_dentro),
        "aparecendo em prints a cápsula precisa aparecer na foto"
    );

    // 3. Desligando "Aparecer em prints": volta a ficar fora dos prints.
    assert!(capsula.definir_excluir_captura(true));
    assert_eq!(afinidade(hwnd_desenho), WDA_EXCLUDEFROMCAPTURE.0);
    esperar_composicao(160);
    let foto_fora_2 = capturar_area_bgra(fundo.rect);
    assert_eq!(
        diferenca_pixels(&foto_fundo_puro, &foto_fora_2),
        0,
        "ao sair dos prints a foto deve voltar a mostrar apenas o fundo"
    );

    // 4. 20 trocas seguidas: mesmos HWNDs, texto e seleção preservados e sem estado intermediário.
    for i in 0..20 {
        let excluir = i % 2 == 1;
        assert!(capsula.definir_excluir_captura(excluir));
        bombear();
        // SAFETY: aguarda o quadro do compositor após a troca.
        let _ = unsafe { DwmFlush() };
        let foto = capturar_area_bgra(fundo.rect);
        let dif_fundo = diferenca_pixels(&foto_fundo_puro, &foto);
        let dif_ilha = diferenca_pixels(&foto_dentro, &foto);
        // Cada foto é a do estado anterior ou a do novo, nunca um intermediário.
        assert!(
            dif_fundo == 0 || dif_ilha < 400,
            "troca {i} (excluir={excluir}): estado intermediário inesperado (dif_fundo={dif_fundo}, dif_ilha={dif_ilha})"
        );
        assert_eq!(capsula.hwnd_desenho(), hwnd_desenho);
        assert_eq!(capsula.hwnd_entrada(), hwnd_entrada);
        assert_eq!(capsula.hwnd_campo(), hwnd_campo);
        assert_eq!(capsula.campo().hwnd_edit(), hwnd_edit);
        assert_eq!(capsula.texto_do_campo(), "texto de teste");
        assert_eq!(capsula.campo().selecao(), (2, 7));
    }

    drop(capsula);
    drop(fundo);

    foco.conferir();
}

#[test]
fn as_tres_janelas_mudam_juntas_e_a_recusa_do_windows_aparece() {
    let _g = exclusivo();

    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        excluir_captura: true,
        foco_no_clique_campo: false,
        ..Default::default()
    })
    .expect("criar cápsula");
    let todas = [
        capsula.hwnd_desenho(),
        capsula.hwnd_entrada(),
        capsula.hwnd_campo(),
    ];

    for (excluir, esperada) in [(false, WDA_NONE), (true, WDA_EXCLUDEFROMCAPTURE)] {
        let mut mudadas = Vec::new();
        assert!(capsula.definir_excluir_captura_com(excluir, |hwnd, aff| {
            assert_eq!(aff, esperada);
            mudadas.push(hwnd);
            Ok(())
        }));
        assert_eq!(mudadas.len(), 3);
        assert!(todas.iter().all(|h| mudadas.contains(h)));
    }

    // Uma janela recusada não deixa as outras para trás.
    let mut chamadas = 0;
    let ok = capsula.definir_excluir_captura_com(true, |_, _| {
        chamadas += 1;
        if chamadas == 1 {
            return Err(Error::from_hresult(windows::core::HRESULT(
                0x80070032_u32 as i32,
            )));
        }
        Ok(())
    });
    assert!(!ok, "deve informar falha quando o Windows recusa");
    assert_eq!(chamadas, 3);
}

// =========================================================================== Prova 5: Diagnóstico

#[test]
fn diagnostico_abre_atualiza_rola_fecha_e_nao_vaza_em_50_ciclos() {
    let _g = exclusivo();
    let foco = VigiaFoco::nova();

    let diag = JanelaDiagnostico::nova_com_opcoes(true, false, Some(96)).expect("criar diag");
    let secs = secoes_ricas();

    // 1. Abre e atualiza sem criar outra janela.
    diag.mostrar(&secs, (300, 300)).expect("abrir diag");
    bombear();
    assert!(diag.esta_aberta());
    let hwnd1 = diag.hwnd().expect("hwnd aberta");
    assert_eq!(afinidade(hwnd1), WDA_EXCLUDEFROMCAPTURE.0);
    diag.verificar_sem_corte_ou_sobreposicao()
        .expect("layout 100% válido");

    diag.mostrar(&secs, (300, 300)).expect("atualizar diag");
    bombear();
    assert_eq!(
        diag.hwnd(),
        Some(hwnd1),
        "reabrir deve atualizar a mesma janela"
    );

    // 2. Conteúdo alto o suficiente para exigir rolagem.
    let mut muitas = secs.clone();
    for i in 0..8 {
        muitas.push(Secao {
            titulo: format!("Extra {i}"),
            linhas: (0..8)
                .map(|j| {
                    (
                        format!("Chave {i}.{j}"),
                        format!("Valor longo de teste {i}.{j}"),
                    )
                })
                .collect(),
        });
    }
    diag.mostrar(&muitas, (300, 300)).expect("abrir diag alto");
    bombear();
    assert!(diag.max_rolagem() > 0, "conteúdo grande precisa rolar");
    assert_eq!(diag.rolagem(), 0);

    // Roda do mouse para baixo.
    // SAFETY: envia `WM_MOUSEWHEEL` diretamente à janela de teste.
    unsafe {
        SendMessageW(
            hwnd1,
            WM_MOUSEWHEEL,
            Some(WPARAM(((-120i16 as u16) as usize) << 16)),
            Some(LPARAM(0)),
        );
    }
    assert!(diag.rolagem() > 0, "roda do mouse deve rolar para baixo");

    // PageDown / End / Home / PageUp.
    // SAFETY: envia teclas de rolagem diretamente à janela de teste.
    unsafe {
        SendMessageW(
            hwnd1,
            WM_KEYDOWN,
            Some(WPARAM(usize::from(VK_NEXT.0))),
            Some(LPARAM(0)),
        );
        let apos_pgdn = diag.rolagem();
        assert!(apos_pgdn > 0);
        SendMessageW(
            hwnd1,
            WM_KEYDOWN,
            Some(WPARAM(usize::from(VK_END.0))),
            Some(LPARAM(0)),
        );
        assert_eq!(diag.rolagem(), diag.max_rolagem());
        SendMessageW(
            hwnd1,
            WM_KEYDOWN,
            Some(WPARAM(usize::from(VK_PRIOR.0))),
            Some(LPARAM(0)),
        );
        assert!(diag.rolagem() < diag.max_rolagem());
        SendMessageW(
            hwnd1,
            WM_KEYDOWN,
            Some(WPARAM(usize::from(VK_HOME.0))),
            Some(LPARAM(0)),
        );
        assert_eq!(diag.rolagem(), 0);
    }

    // 3. Fecha com Esc.
    // SAFETY: envia `VK_ESCAPE` diretamente à janela de teste.
    unsafe {
        SendMessageW(
            hwnd1,
            WM_KEYDOWN,
            Some(WPARAM(usize::from(VK_ESCAPE.0))),
            Some(LPARAM(0)),
        );
    }
    bombear();
    assert!(!diag.esta_aberta(), "Esc deve fechar o diagnóstico");

    // 4. Reabre e fecha pelo botão "Fechar".
    diag.mostrar(&secs, (300, 300)).expect("reabrir diag");
    bombear();
    let hwnd2 = diag.hwnd().expect("hwnd2");
    let btn = diag.hwnd_botao_fechar().expect("botão fechar");
    // SAFETY: envia `WM_COMMAND` de clique do botão diretamente à janela de teste.
    unsafe {
        SendMessageW(
            hwnd2,
            WM_COMMAND,
            Some(WPARAM((BN_CLICKED as usize) << 16 | 1)),
            Some(LPARAM(btn.0 as isize)),
        );
    }
    bombear();
    assert!(
        !diag.esta_aberta(),
        "botão Fechar deve fechar o diagnóstico"
    );

    // 5. 50 ciclos de abrir e fechar sem vazar handles, GDI ou USER.
    // Aquece um ciclo antes da medição base.
    diag.mostrar(&secs, (300, 300)).expect("aquecer");
    bombear();
    diag.fechar();
    bombear();

    let (h0, gdi0, user0) = recursos_processo();
    for _ in 0..50 {
        diag.mostrar(&secs, (300, 300)).expect("ciclo abrir");
        bombear();
        diag.fechar();
        bombear();
    }
    let (h1, gdi1, user1) = recursos_processo();
    assert!(
        h1 <= h0 + 8,
        "vazamento de handles do Windows após 50 ciclos: antes={h0} depois={h1}"
    );
    assert!(
        gdi1 <= gdi0 + 2,
        "vazamento de objetos GDI após 50 ciclos: antes={gdi0} depois={gdi1}"
    );
    assert!(
        user1 <= user0 + 2,
        "vazamento de objetos USER após 50 ciclos: antes={user0} depois={user1}"
    );

    foco.conferir();
}

#[test]
fn diagnostico_escalas_100_e_150_sem_corte_e_com_fotos() {
    let _g = exclusivo();
    let foco = VigiaFoco::nova();
    let secs = secoes_ricas();

    for (pct, dpi) in [(100u32, 96u32), (150u32, 144u32)] {
        let diag = JanelaDiagnostico::nova_com_opcoes(false, false, Some(dpi))
            .expect("criar diag para escala");
        diag.mostrar(&secs, (300, 300)).expect("abrir diag escala");
        bombear();

        diag.verificar_sem_corte_ou_sobreposicao()
            .unwrap_or_else(|e| panic!("falha de layout em {pct}%: {e}"));

        let hwnd = diag.hwnd().expect("hwnd diag");
        let mut rc = RECT::default();
        // SAFETY: lê retângulo da janela de diagnóstico criada pelo teste.
        unsafe {
            GetWindowRect(hwnd, &mut rc).expect("GetWindowRect");
        }
        let area_foto = RetanguloPx {
            x: rc.left - 12,
            y: rc.top - 12,
            largura: (rc.right - rc.left) + 24,
            altura: (rc.bottom - rc.top) + 24,
        };
        // Fundo opaco próprio do teste cobrindo exatamente a área fotografada.
        let fundo = FundoDuasCores::criar(area_foto);
        // Coloca o diagnóstico acima do fundo do teste sem ativar.
        // SAFETY: ordena apenas as duas janelas do próprio teste.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        esperar_composicao(100);

        let bgra = capturar_area_bgra(fundo.rect);
        let caminho = std::env::temp_dir().join(format!("noclip_diag_{pct}.bmp"));
        salvar_bmp_bgra(&caminho, fundo.rect.largura, fundo.rect.altura, &bgra);
        eprintln!("FOTO_DIAG_{pct}={}", caminho.display());

        diag.fechar();
        drop(fundo);
        bombear();
    }

    foco.conferir();
}
