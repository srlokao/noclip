#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use noclip_ui::janela::{
    ESTILO_EX_DESENHO_BITS, ESTILO_EX_ENTRADA_BITS, NOME_CLASSE_DESENHO, NOME_CLASSE_ENTRADA,
};
use noclip_win::{
    atalho::ID_ATALHO_PADRAO,
    inspecao::{
        AFINIDADE_EXCLUIR_CAPTURA, BIT_EX_TRANSPARENT, afinidade_captura, enviar_atalho,
        enviar_fechar, estilo_estendido, janela_em_primeiro_plano, janela_visivel,
        listar_janelas_classe, mutex_instancia_existe,
    },
};

const NOCLIP_EXE: &str = env!("CARGO_BIN_EXE_Noclip");
const TIMEOUT_ABERTURA: Duration = Duration::from_millis(1800);
const TIMEOUT_FECHAMENTO: Duration = Duration::from_millis(1800);
static CONTADOR_TEMP: AtomicU64 = AtomicU64::new(0);
/// Os dois testes criam cápsulas e um deles conta as janelas abertas: rodam um de cada vez.
static UMA_CAPSULA: Mutex<()> = Mutex::new(());

struct PastaTemp {
    caminho: PathBuf,
}

impl PastaTemp {
    fn criar(nome: &str) -> Self {
        let seq = CONTADOR_TEMP.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("relógio do sistema")
            .as_nanos();
        let caminho = std::env::temp_dir().join(format!(
            "noclip_teste_abertura_{nome}_{}_{seq}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&caminho).expect("falha ao criar pasta temporária");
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

/// Garante que apenas o processo aberto por este teste seja encerrado, mesmo em caso de falha.
struct ProcessoTeste {
    child: Child,
}

impl ProcessoTeste {
    fn iniciar(args: &[&str], localappdata: &Path) -> std::io::Result<Self> {
        let child = Command::new(NOCLIP_EXE)
            .args(args)
            .env("LOCALAPPDATA", localappdata)
            .spawn()?;
        Ok(Self { child })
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
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

impl Drop for ProcessoTeste {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn aguardar_janelas_visiveis(pid: u32, timeout: Duration) -> Option<(usize, usize)> {
    let limite = Instant::now() + timeout;

    loop {
        let desenhos = listar_janelas_classe(NOME_CLASSE_DESENHO);
        let entradas = listar_janelas_classe(NOME_CLASSE_ENTRADA);

        let d = desenhos.iter().find(|(_, p)| *p == pid).map(|(h, _)| *h);
        let e = entradas.iter().find(|(_, p)| *p == pid).map(|(h, _)| *h);

        if let (Some(hd), Some(he)) = (d, e)
            && janela_visivel(hd)
            && janela_visivel(he)
        {
            return Some((hd, he));
        }

        if Instant::now() >= limite {
            return None;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn aguardar_visibilidade(hwnd: usize, esperado: bool, timeout: Duration) -> bool {
    let limite = Instant::now() + timeout;
    loop {
        if janela_visivel(hwnd) == esperado {
            return true;
        }
        if Instant::now() >= limite {
            return false;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn ciclo_de_vida_capsula() {
    let _vez = UMA_CAPSULA.lock().unwrap_or_else(PoisonError::into_inner);
    if mutex_instancia_existe() {
        eprintln!(
            "AVISO: Noclip_SingleInstance_Mutex já existe (outro Noclip está aberto); pulando teste de abertura."
        );
        return;
    }

    let localappdata = PastaTemp::criar("ciclo");
    // A primeira execução de um arquivo recém-compilado demora bem mais que as outras, até sem abrir
    // janela. Fica fora do prazo, que mede só a abertura da cápsula.
    let inicio = Instant::now();
    let _ = Command::new(NOCLIP_EXE)
        .arg("--versao")
        .env("LOCALAPPDATA", localappdata.caminho())
        .status();
    let sem_janela = inicio.elapsed();

    // 1. Primeira cópia abre e fica visível sem roubar o foco.
    let mut primeira =
        ProcessoTeste::iniciar(&[], localappdata.caminho()).expect("falha ao iniciar Noclip.exe");
    let (hwnd_desenho, hwnd_entrada) = aguardar_janelas_visiveis(primeira.pid(), TIMEOUT_ABERTURA)
        .unwrap_or_else(|| {
            panic!("as duas janelas do Noclip não ficaram visíveis a tempo; sem janela, o programa levou {sem_janela:?}")
        });

    assert!(
        ![hwnd_desenho, hwnd_entrada].contains(&janela_em_primeiro_plano()),
        "a cápsula roubou o foco da janela em primeiro plano"
    );

    // 2. Estilos e afinidade de captura das duas janelas.
    let ex_desenho = estilo_estendido(hwnd_desenho);
    let ex_entrada = estilo_estendido(hwnd_entrada);

    assert_eq!(
        ex_desenho & ESTILO_EX_DESENHO_BITS,
        ESTILO_EX_DESENHO_BITS,
        "janela de desenho sem todos os estilos esperados: 0x{ex_desenho:08X}"
    );
    assert_eq!(
        ex_entrada & ESTILO_EX_ENTRADA_BITS,
        ESTILO_EX_ENTRADA_BITS,
        "janela de entrada sem todos os estilos esperados: 0x{ex_entrada:08X}"
    );
    assert_eq!(
        ex_entrada & BIT_EX_TRANSPARENT,
        0,
        "janela de entrada não pode ter WS_EX_TRANSPARENT"
    );
    assert_eq!(
        afinidade_captura(hwnd_desenho).expect("afinidade desenho"),
        AFINIDADE_EXCLUIR_CAPTURA,
        "janela de desenho deve estar excluída da captura"
    );
    assert_eq!(
        afinidade_captura(hwnd_entrada).expect("afinidade entrada"),
        AFINIDADE_EXCLUIR_CAPTURA,
        "janela de entrada deve estar excluída da captura"
    );

    // 3. Esconde via mensagem WM_HOTKEY e confirma que a segunda cópia reexibe a primeira e sai com 0.
    enviar_atalho(hwnd_entrada, ID_ATALHO_PADRAO).expect("falha ao enviar WM_HOTKEY");

    assert!(
        aguardar_visibilidade(hwnd_desenho, false, Duration::from_millis(500)),
        "WM_HOTKEY deveria esconder a janela de desenho"
    );
    assert!(
        aguardar_visibilidade(hwnd_entrada, false, Duration::from_millis(500)),
        "WM_HOTKEY deveria esconder a janela de entrada"
    );

    let mut segunda = ProcessoTeste::iniciar(&[], localappdata.caminho())
        .expect("falha ao iniciar segunda cópia");
    let status_segunda = segunda
        .aguardar_saida(TIMEOUT_ABERTURA)
        .expect("segunda cópia não encerrou a tempo");
    assert_eq!(
        status_segunda.code(),
        Some(0),
        "segunda cópia deve terminar com código 0"
    );

    assert!(
        aguardar_visibilidade(hwnd_desenho, true, Duration::from_millis(500)),
        "segunda cópia deveria reexibir a janela de desenho já aberta"
    );
    assert!(
        aguardar_visibilidade(hwnd_entrada, true, Duration::from_millis(500)),
        "segunda cópia deveria reexibir a janela de entrada já aberta"
    );

    // Só as cópias deste teste: a tela de demonstração usa as mesmas classes de janela.
    let nossas = |classe| {
        let mut janelas = listar_janelas_classe(classe);
        janelas.retain(|(_, pid)| [primeira.pid(), segunda.pid()].contains(pid));
        janelas
    };
    let desenhos = nossas(NOME_CLASSE_DESENHO);
    let entradas = nossas(NOME_CLASSE_ENTRADA);
    assert_eq!(
        desenhos.len(),
        1,
        "deve existir apenas uma janela de desenho"
    );
    assert_eq!(
        entradas.len(),
        1,
        "deve existir apenas uma janela de entrada"
    );

    assert!(
        ![hwnd_desenho, hwnd_entrada].contains(&janela_em_primeiro_plano()),
        "a segunda cópia alterou a janela em primeiro plano"
    );

    // 4. WM_CLOSE encerra limpo com código 0, com o motor junto e sem demora.
    let fechou = Instant::now();
    enviar_fechar(hwnd_entrada).expect("falha ao enviar WM_CLOSE");

    let status_primeira = primeira
        .aguardar_saida(TIMEOUT_FECHAMENTO)
        .expect("primeira cópia não encerrou após WM_CLOSE");
    let tempo = fechou.elapsed();
    assert!(
        tempo < Duration::from_secs(1),
        "levou {tempo:?} para fechar"
    );
    assert_eq!(
        status_primeira.code(),
        Some(0),
        "WM_CLOSE deve encerrar com código 0"
    );

    // 5. Depois de fechar, o mutex foi solto e dá para abrir de novo.
    assert!(
        !mutex_instancia_existe(),
        "o mutex deve estar livre após o encerramento"
    );

    let mut reabertura =
        ProcessoTeste::iniciar(&[], localappdata.caminho()).expect("falha ao reabrir Noclip.exe");
    let (_, hwnd_entrada_2) = aguardar_janelas_visiveis(reabertura.pid(), TIMEOUT_ABERTURA)
        .expect("não foi possível reabrir a cápsula após o fechamento");

    enviar_fechar(hwnd_entrada_2).expect("falha ao enviar WM_CLOSE na reabertura");

    let status_reabertura = reabertura
        .aguardar_saida(TIMEOUT_FECHAMENTO)
        .expect("cópia reaberta não encerrou após WM_CLOSE");
    assert_eq!(
        status_reabertura.code(),
        Some(0),
        "reabertura deve encerrar com código 0"
    );
}

#[test]
fn conferencia_e_argumentos_cli() {
    let _vez = UMA_CAPSULA.lock().unwrap_or_else(PoisonError::into_inner);
    let localappdata = PastaTemp::criar("cli");

    let status_conferir = Command::new(NOCLIP_EXE)
        .arg("--conferir")
        .env("LOCALAPPDATA", localappdata.caminho())
        .status()
        .expect("falha ao rodar Noclip.exe --conferir");
    assert_eq!(status_conferir.code(), Some(0));

    let status_versao = Command::new(NOCLIP_EXE)
        .arg("--versao")
        .env("LOCALAPPDATA", localappdata.caminho())
        .status()
        .expect("falha ao rodar Noclip.exe --versao");
    assert_eq!(status_versao.code(), Some(0));

    let status_invalido = Command::new(NOCLIP_EXE)
        .arg("--desconhecido")
        .env("LOCALAPPDATA", localappdata.caminho())
        .status()
        .expect("falha ao rodar Noclip.exe --desconhecido");
    assert_eq!(status_invalido.code(), Some(2));
}
