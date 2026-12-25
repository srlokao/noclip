//! Prova 4: no `Noclip.exe` real com `LOCALAPPDATA` temporária, abre o menu por `WM_RBUTTONUP`,
//! escolhe "Mostrar" por `Select`, liga "Aparecer em prints" por `Toggle`, confere `estado.json`
//! e sai por `Invoke` com código 0.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus},
    sync::{
        Once,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use noclip_core::estado::Estado;
use noclip_ui::janela::{NOME_CLASSE_DESENHO, NOME_CLASSE_ENTRADA};
use noclip_win::inspecao::{
    AFINIDADE_EXCLUIR_CAPTURA, afinidade_captura, enviar_botao_direito, janela_em_primeiro_plano,
    janela_visivel, listar_janelas_classe, mutex_instancia_existe, tamanho_janela,
};
use windows::Win32::{
    Foundation::HWND,
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoIncrementMTAUsage,
        CoInitializeEx,
    },
    UI::Accessibility::{
        CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomationElement,
        IUIAutomationInvokePattern, IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern,
        TreeScope_Children, UIA_InvokePatternId, UIA_SelectionItemPatternId, UIA_TogglePatternId,
    },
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
            "noclip_teste_leitor_{nome}_{}_{seq}_{nanos}",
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

fn criar_uia() -> IUIAutomation {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        // SAFETY: mantém o MTA vivo para o processo do teste.
        unsafe {
            let _ = CoIncrementMTAUsage();
        }
    });
    // SAFETY: inicializa a thread do cliente UIA como MTA e instancia `CUIAutomation8`.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
            .or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))
            .expect("criar IUIAutomation")
    }
}

/// O menu refaz a lista a cada mudança: um elemento lido nesse instante pode já não valer.
fn achar_filho_por_nome(uia: &IUIAutomation, hwnd: usize, nome_alvo: &str) -> IUIAutomationElement {
    let mut achado = None;
    let mut nomes = Vec::new();
    aguardar_condicao(Duration::from_millis(900), || {
        nomes.clear();
        // SAFETY: consulta somente os filhos diretos do `HWND` criado pelo processo de teste.
        let busca = || unsafe {
            let raiz = uia.ElementFromHandle(HWND(hwnd as *mut c_void))?;
            let filhos = raiz.FindAll(TreeScope_Children, &uia.CreateTrueCondition()?)?;
            for i in 0..filhos.Length()? {
                let el = filhos.GetElement(i)?;
                let nome = String::from_utf16_lossy(&el.CurrentName()?);
                if nome == nome_alvo {
                    return Ok(Some(el));
                }
                nomes.push(nome);
            }
            windows::core::Result::Ok(None)
        };
        achado = { busca }().ok().flatten();
        achado.is_some()
    });
    achado.unwrap_or_else(|| panic!("filho {nome_alvo:?} não encontrado em {nomes:?}"))
}

#[test]
fn prova_4_leitor_no_noclip_exe_real() {
    if mutex_instancia_existe() {
        eprintln!(
            "AVISO: Noclip_SingleInstance_Mutex já existe (outro Noclip está aberto); pulando prova 4."
        );
        return;
    }

    let localappdata = PastaTemp::criar("real");
    let pasta_noclip = localappdata.caminho().join("Noclip");
    fs::create_dir_all(&pasta_noclip).expect("criar pasta Noclip temporária");
    let caminho_estado = pasta_noclip.join("estado.json");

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

    // 1. Abre o menu por WM_RBUTTONUP.
    enviar_botao_direito(hwnd_entrada, 10, 10).expect("WM_RBUTTONUP");
    assert!(
        aguardar_condicao(Duration::from_millis(900), || {
            tamanho_janela(hwnd_entrada).is_ok_and(|(_, h)| h > 150)
        }),
        "WM_RBUTTONUP deveria abrir o menu"
    );

    // 2. Cliente UIA em outra thread executa Select("Mostrar"), Toggle("Aparecer em prints") e Invoke("Sair").
    let caminho_estado_cl = caminho_estado.clone();
    let acoes = thread::spawn(move || {
        let uia = criar_uia();

        // Escolher "Mostrar" por Select.
        let mostrar = achar_filho_por_nome(&uia, hwnd_entrada, "Mostrar");
        // SAFETY: invoca `ISelectionItemProvider::Select` no elemento do processo de teste.
        unsafe {
            let pat: IUIAutomationSelectionItemPattern = mostrar
                .GetCurrentPatternAs(UIA_SelectionItemPatternId)
                .expect("SelectionItemPattern em Mostrar");
            pat.Select().expect("Select em Mostrar");
        }
        assert!(
            aguardar_condicao(Duration::from_millis(900), || {
                Estado::carregar(&caminho_estado_cl).mode.as_deref() == Some("mostrar")
            }),
            "Select em Mostrar deve gravar mode='mostrar' em estado.json"
        );

        // Ligar "Aparecer em prints" por Toggle.
        let prints = achar_filho_por_nome(&uia, hwnd_entrada, "Aparecer em prints");
        // SAFETY: invoca `IToggleProvider::Toggle` no elemento do processo de teste.
        unsafe {
            let pat: IUIAutomationTogglePattern = prints
                .GetCurrentPatternAs(UIA_TogglePatternId)
                .expect("TogglePattern em Aparecer em prints");
            pat.Toggle().expect("Toggle em Aparecer em prints");
        }
        assert!(
            aguardar_condicao(Duration::from_millis(900), || {
                Estado::carregar(&caminho_estado_cl).visible_in_capture
                    && afinidade_captura(hwnd_desenho).ok() == Some(0)
            }),
            "Toggle em Aparecer em prints deve gravar visible_in_capture=true"
        );

        // Sair por Invoke.
        let sair = achar_filho_por_nome(&uia, hwnd_entrada, "Sair");
        // SAFETY: invoca `IInvokeProvider::Invoke` no botão Sair.
        unsafe {
            let pat: IUIAutomationInvokePattern = sair
                .GetCurrentPatternAs(UIA_InvokePatternId)
                .expect("InvokePattern em Sair");
            pat.Invoke().expect("Invoke em Sair");
        }
    });

    acoes.join().expect("thread do cliente UIA falhou");

    let status = noclip
        .aguardar_saida(TIMEOUT)
        .expect("Invoke em Sair deveria encerrar Noclip.exe");
    assert_eq!(status.code(), Some(0), "Sair deve encerrar com código 0");

    let est_salvo = Estado::carregar(&caminho_estado);
    assert_eq!(est_salvo.mode.as_deref(), Some("mostrar"));
    assert!(est_salvo.visible_in_capture);
}
