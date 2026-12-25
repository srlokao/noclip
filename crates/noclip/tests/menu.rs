//! Prova 4: testa o `Noclip.exe` real com `LOCALAPPDATA` temporária, botão direito, cliques nos
//! itens do menu, persistência em `estado.json` (preservando chaves desconhecidas), reabertura e "Sair".
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use noclip_core::{
    capsula::{Area, Machine},
    contrato::{Mode, View},
    estado::Estado,
};
use noclip_ui::{
    diagnostico::NOME_CLASSE_DIAGNOSTICO,
    janela::{NOME_CLASSE_DESENHO, NOME_CLASSE_ENTRADA},
    vistas::{Disposicao, LINHA_H, Medidor, dispor},
};
use noclip_win::inspecao::{
    AFINIDADE_EXCLUIR_CAPTURA, afinidade_captura, enviar_botao_direito, enviar_clique,
    enviar_fechar, janela_em_primeiro_plano, janela_visivel, listar_janelas_classe,
    mutex_instancia_existe, tamanho_janela,
};

const NOCLIP_EXE: &str = env!("CARGO_BIN_EXE_Noclip");
const TIMEOUT: Duration = Duration::from_millis(1900);
static SEQ: AtomicU64 = AtomicU64::new(0);

struct PastaTemp {
    caminho: PathBuf,
}

impl PastaTemp {
    fn criar(nome: &str) -> Self {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("relógio")
            .as_nanos();
        let caminho = std::env::temp_dir().join(format!(
            "noclip_teste_menu_{nome}_{}_{seq}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&caminho).expect("criar pasta temporária");
        Self { caminho }
    }

    fn caminho(&self) -> &Path {
        &self.caminho
    }
}

impl Drop for PastaTemp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.caminho);
    }
}

struct ProcessoNoclip {
    child: Child,
}

impl ProcessoNoclip {
    fn iniciar(localappdata: &Path) -> Self {
        let child = Command::new(NOCLIP_EXE)
            .env("LOCALAPPDATA", localappdata)
            .spawn()
            .expect("iniciar Noclip.exe");
        Self { child }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn aguardar_saida(&mut self, timeout: Duration) -> Option<ExitStatus> {
        let limite = Instant::now() + timeout;
        loop {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Some(status);
            }
            if Instant::now() >= limite {
                return None;
            }
            thread::sleep(Duration::from_millis(15));
        }
    }
}

impl Drop for ProcessoNoclip {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

struct MedidorSimples;
impl Medidor for MedidorSimples {
    fn largura(&self, texto: &str, px: f32, _semibold: bool) -> f32 {
        texto.chars().count() as f32 * px * 0.52
    }
}

fn aguardar_janelas(pid: u32, timeout: Duration) -> Option<(usize, usize)> {
    let limite = Instant::now() + timeout;
    loop {
        let d = listar_janelas_classe(NOME_CLASSE_DESENHO)
            .into_iter()
            .find(|(_, p)| *p == pid)
            .map(|(h, _)| h);
        let e = listar_janelas_classe(NOME_CLASSE_ENTRADA)
            .into_iter()
            .find(|(_, p)| *p == pid)
            .map(|(h, _)| h);
        if let (Some(hd), Some(he)) = (d, e)
            && janela_visivel(hd)
            && janela_visivel(he)
        {
            return Some((hd, he));
        }
        if Instant::now() >= limite {
            return None;
        }
        thread::sleep(Duration::from_millis(15));
    }
}

fn altura(hwnd: usize) -> i32 {
    tamanho_janela(hwnd).expect("tamanho da janela").1
}

/// Como fica o Noclip desconectado do teste numa página do menu.
fn pagina(view: View) -> Disposicao {
    let mut m = Machine::default();
    m.view = view;
    dispor(&m, 1.0, &MedidorSimples)
}

/// Clica no meio de uma área de uma página do menu, só com ela na tela.
fn clicar_na_pagina(hwnd_entrada: usize, escala: f32, view: View, area: Area) {
    let disp = pagina(view);
    let alta = (disp.altura * escala).round() as i32;
    assert!(
        aguardar_condicao(Duration::from_millis(900), || {
            (altura(hwnd_entrada) - alta).abs() <= 1
        }),
        "a página {view:?} não apareceu"
    );
    let (_, caixa) = disp
        .areas
        .iter()
        .find(|(a, _)| *a == area)
        .unwrap_or_else(|| panic!("área {area:?} não encontrada em {view:?}"));
    let x = ((caixa.x0 + caixa.x1) * 0.5 * escala).round() as i32;
    let y = ((caixa.y0 + caixa.y1) * 0.5 * escala).round() as i32;
    enviar_clique(hwnd_entrada, x, y).expect("enviar clique");
}

fn aguardar_condicao(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let limite = Instant::now() + timeout;
    while Instant::now() < limite {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    cond()
}

#[test]
fn menu_real_persiste_escolhas_e_sair_encerra_com_zero() {
    if mutex_instancia_existe() {
        eprintln!(
            "AVISO: Noclip_SingleInstance_Mutex já existe (outro Noclip está aberto); pulando teste de menu."
        );
        return;
    }

    let localappdata = PastaTemp::criar("real");
    let pasta_noclip = localappdata.caminho().join("Noclip");
    fs::create_dir_all(&pasta_noclip).expect("criar pasta Noclip temporária");
    let caminho_estado = pasta_noclip.join("estado.json");

    // Chave desconhecida precisa sobreviver a todas as gravações de `Remember`.
    fs::write(
        &caminho_estado,
        r#"{"chave_futura": "manter", "outro_numero": 42}"#,
    )
    .expect("gravar estado inicial");

    // 1. Abre Noclip.exe real com LOCALAPPDATA temporária.
    let mut noclip = ProcessoNoclip::iniciar(localappdata.caminho());
    let (hwnd_desenho, hwnd_entrada) =
        aguardar_janelas(noclip.pid(), TIMEOUT).expect("janelas do Noclip não abriram a tempo");
    assert!(
        ![hwnd_desenho, hwnd_entrada].contains(&janela_em_primeiro_plano()),
        "Noclip.exe não pode roubar o foco ao abrir"
    );
    assert_eq!(
        afinidade_captura(hwnd_desenho).expect("afinidade inicial"),
        AFINIDADE_EXCLUIR_CAPTURA
    );

    // 2. Botão direito abre o menu.
    let escala = altura(hwnd_entrada) as f32 / LINHA_H;
    enviar_botao_direito(hwnd_entrada, 10, 10).expect("botão direito");

    // 3. Clica em Modo: Mostrar.
    let mostrar = Area::Mode(Mode::Mostrar);
    clicar_na_pagina(hwnd_entrada, escala, View::Menu, mostrar);
    assert!(
        aguardar_condicao(Duration::from_millis(900), || {
            let est = Estado::carregar(&caminho_estado);
            est.mode.as_deref() == Some("mostrar")
        }),
        "clicar em Mostrar deve gravar mode='mostrar' em estado.json"
    );
    let est = Estado::carregar(&caminho_estado);
    assert_eq!(
        est.desconhecidas()
            .get("chave_futura")
            .and_then(|v| v.as_str()),
        Some("manter"),
        "Remember não pode apagar chaves desconhecidas"
    );

    // 4. Clica em "Menos movimento".
    clicar_na_pagina(hwnd_entrada, escala, View::Menu, Area::Motion);
    assert!(
        aguardar_condicao(Duration::from_millis(900), || {
            Estado::carregar(&caminho_estado).reduced_motion == Some(true)
        }),
        "clicar em Menos movimento deve gravar reduced_motion=true"
    );

    // 5. Clica em "Aparecer em prints".
    clicar_na_pagina(hwnd_entrada, escala, View::Menu, Area::Capture);
    assert!(
        aguardar_condicao(Duration::from_millis(900), || {
            Estado::carregar(&caminho_estado).visible_in_capture
                && afinidade_captura(hwnd_desenho).ok() == Some(0)
        }),
        "clicar em Aparecer em prints deve gravar visible_in_capture=true e remover WDA_EXCLUDEFROMCAPTURE"
    );

    // 5b. Na página de dados, "Abrir diagnóstico" abre a janela nativa, que fecha.
    clicar_na_pagina(hwnd_entrada, escala, View::Menu, Area::Dados);
    clicar_na_pagina(hwnd_entrada, escala, View::Dados, Area::Diag);
    let mut hwnd_diag = None;
    assert!(
        aguardar_condicao(Duration::from_millis(900), || {
            hwnd_diag = listar_janelas_classe(NOME_CLASSE_DIAGNOSTICO)
                .into_iter()
                .find(|(_, p)| *p == noclip.pid())
                .map(|(h, _)| h);
            hwnd_diag.is_some_and(janela_visivel)
        }),
        "clicar em Abrir diagnóstico deve abrir a janela Noclip_Diagnostico"
    );
    enviar_fechar(hwnd_diag.unwrap()).expect("fechar janela de diagnóstico");
    assert!(
        aguardar_condicao(Duration::from_millis(900), || {
            !listar_janelas_classe(NOME_CLASSE_DIAGNOSTICO)
                .into_iter()
                .any(|(_, p)| p == noclip.pid())
        }),
        "janela de diagnóstico deve fechar após WM_CLOSE"
    );

    // 6. Volta para o menu, que pode ter se fechado sozinho, clica em "Sair" e verifica código 0.
    if altura(hwnd_entrada) as f32 > LINHA_H * escala * 1.5 {
        clicar_na_pagina(hwnd_entrada, escala, View::Dados, Area::Voltar);
    } else {
        enviar_botao_direito(hwnd_entrada, 10, 10).expect("botão direito");
    }
    clicar_na_pagina(hwnd_entrada, escala, View::Menu, Area::Quit);
    let status = noclip
        .aguardar_saida(TIMEOUT)
        .expect("clicar em Sair deveria encerrar o Noclip");
    assert_eq!(status.code(), Some(0), "Sair deve encerrar com código 0");

    // 7. Confere estado.json após sair: escolhas, posição e chaves desconhecidas preservadas.
    let est_salvo = Estado::carregar(&caminho_estado);
    assert_eq!(est_salvo.mode.as_deref(), Some("mostrar"));
    assert_eq!(est_salvo.reduced_motion, Some(true));
    assert!(est_salvo.visible_in_capture);
    assert!(est_salvo.x.is_some() && est_salvo.y.is_some());
    assert_eq!(
        est_salvo
            .desconhecidas()
            .get("chave_futura")
            .and_then(|v| v.as_str()),
        Some("manter")
    );
    assert_eq!(
        est_salvo
            .desconhecidas()
            .get("outro_numero")
            .and_then(|v| v.as_i64()),
        Some(42)
    );

    // 8. Reabre e confirma que as escolhas continuam valendo (ex.: visible_in_capture = true).
    let mut noclip2 = ProcessoNoclip::iniciar(localappdata.caminho());
    let (hwnd_desenho_2, hwnd_entrada_2) =
        aguardar_janelas(noclip2.pid(), TIMEOUT).expect("reabertura do Noclip falhou");
    assert_eq!(
        afinidade_captura(hwnd_desenho_2).expect("afinidade na reabertura"),
        0,
        "escolha visible_in_capture=true deve persistir ao reabrir"
    );

    // Fecha limpo com WM_CLOSE.
    enviar_fechar(hwnd_entrada_2).expect("enviar WM_CLOSE na reabertura");
    let status2 = noclip2
        .aguardar_saida(TIMEOUT)
        .expect("reabertura não encerrou após WM_CLOSE");
    assert_eq!(status2.code(), Some(0));
}
