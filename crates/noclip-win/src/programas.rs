use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use noclip_core::catalogo;
use noclip_core::descrever;
use noclip_core::texto;
use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, PWSTR, w};

const VERSAO_CACHE: u32 = 1;
const ARQUIVO_CACHE: &str = "programas.json";
const PRAZO_CATALOGO_PADRAO: Duration = Duration::from_secs(10);
const PREFIXO_APPS_FOLDER: &str = "shell:AppsFolder\\";

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub type LeitorCatalogo = Arc<dyn Fn() -> Vec<(String, String)> + Send + Sync>;
pub type AbridorAlvo = Arc<dyn Fn(&str) -> io::Result<()> + Send + Sync>;

#[derive(Debug, Serialize, Deserialize)]
struct CacheProgramas {
    versao: u32,
    itens: Vec<(String, String)>,
}

struct ComGuard;

impl ComGuard {
    fn iniciar() -> Option<Self> {
        // SAFETY: inicializa COM em modo STA apenas para a thread atual.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() { Some(Self) } else { None }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: emparelhado com `CoInitializeEx` bem-sucedido na mesma thread.
        unsafe { CoUninitialize() };
    }
}

fn pwstr_para_string(ptr: PWSTR) -> String {
    if ptr.0.is_null() {
        return String::new();
    }
    // SAFETY: `ptr` foi alocado pelo Shell via `CoTaskMemAlloc` e terminado em NUL.
    let s = unsafe { ptr.to_string() }.unwrap_or_default();
    // SAFETY: libera a memória alocada por `IShellItem::GetDisplayName`.
    unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
    s
}

fn ler_apps_folder_com() -> windows::core::Result<Vec<(String, String)>> {
    // SAFETY: `w!("shell:AppsFolder")` é uma string estática UTF-16 terminada em NUL.
    let folder: IShellItem = unsafe { SHCreateItemFromParsingName(w!("shell:AppsFolder"), None) }?;
    // SAFETY: `BHID_EnumItems` solicita o enumerador padrão de itens da pasta virtual.
    let enumerator: IEnumShellItems = unsafe { folder.BindToHandler(None, &BHID_EnumItems) }?;

    let mut entries = Vec::new();
    let mut batch: [Option<IShellItem>; 1] = [None];
    let mut fetched = 0u32;

    loop {
        // SAFETY: `batch` tem 1 slot e `fetched` aponta para `u32` válido na pilha.
        let hr = unsafe { enumerator.Next(&mut batch, Some(&mut fetched)) };
        if hr.is_err() || fetched == 0 {
            break;
        }
        let Some(item) = batch[0].take() else {
            break;
        };
        // SAFETY: `item` é um `IShellItem` válido retornado por `IEnumShellItems::Next`.
        let Ok(nome_ptr) = (unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }) else {
            continue;
        };
        let nome = pwstr_para_string(nome_ptr);

        // SAFETY: `item` é um `IShellItem` válido; `SIGDN_PARENTRELATIVEPARSING` retorna o ID relativo.
        let Ok(alvo_ptr) = (unsafe { item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) }) else {
            continue;
        };
        let alvo_rel = pwstr_para_string(alvo_ptr);
        if !alvo_rel.is_empty() {
            entries.push((nome, format!("{PREFIXO_APPS_FOLDER}{alvo_rel}")));
        }
    }

    Ok(entries)
}

/// `(nome, alvo)` de tudo o que `shell:AppsFolder` mostra; vazio se o Shell não responder.
pub fn apps_folder_entries() -> Vec<(String, String)> {
    let Some(_com) = ComGuard::iniciar() else {
        return Vec::new();
    };
    ler_apps_folder_com().unwrap_or_default()
}

/// As duas pastas padrão do Menu Iniciar (`APPDATA` e `PROGRAMDATA`).
pub fn raizes_menu_iniciar() -> Vec<PathBuf> {
    let mut raizes = Vec::new();
    for var in ["APPDATA", "PROGRAMDATA"] {
        if let Some(base) = std::env::var_os(var)
            && !base.is_empty()
        {
            raizes.push(
                PathBuf::from(base)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs"),
            );
        }
    }
    raizes
}

fn coletar_lnk(pasta: &Path, destino: &mut Vec<PathBuf>) {
    let Ok(leitura) = fs::read_dir(pasta) else {
        return;
    };
    for entrada in leitura.flatten() {
        let caminho = entrada.path();
        // O tipo da entrada não segue junções nem links, que poderiam formar um ciclo.
        if entrada.file_type().is_ok_and(|t| t.is_dir()) {
            coletar_lnk(&caminho, destino);
        } else if caminho
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            destino.push(caminho);
        }
    }
}

/// Atalhos `.lnk` das pastas, na ordem de `sorted(root.rglob("*.lnk"))`, que ignora caixa.
pub fn start_menu_entries(raizes: &[PathBuf]) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for raiz in raizes {
        let mut arquivos = Vec::new();
        coletar_lnk(raiz, &mut arquivos);
        arquivos.sort_by_cached_key(|c| {
            c.to_string_lossy()
                .to_lowercase()
                .split('\\')
                .map(str::to_owned)
                .collect::<Vec<_>>()
        });
        for caminho in arquivos {
            let Some(stem) = caminho.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            entries.push((stem.to_owned(), caminho.to_string_lossy().into_owned()));
        }
    }
    entries
}

/// O que o `AppsFolder` deu ou, se ele não respondeu, os atalhos do Menu Iniciar.
pub fn entradas_ou_atalhos(
    apps_folder: Vec<(String, String)>,
    raizes: &[PathBuf],
) -> Vec<(String, String)> {
    if apps_folder.is_empty() {
        start_menu_entries(raizes)
    } else {
        apps_folder
    }
}

/// Abre um alvo (item do catálogo ou URL já validada) via `ShellExecuteW`.
pub fn abrir_alvo_real(alvo: &str) -> io::Result<()> {
    let alvo_w: Vec<u16> = alvo.encode_utf16().chain(std::iter::once(0)).collect();
    // Extensões do Shell podem exigir COM na thread; se ela já usa outro modo, segue sem.
    let _com = ComGuard::iniciar();
    // SAFETY: `alvo_w` é uma string UTF-16 terminada em NUL válida durante a chamada. Verbo nulo
    // é a ação padrão do item, como em `os.startfile`.
    let ret = unsafe {
        ShellExecuteW(
            None,
            PCWSTR::null(),
            PCWSTR(alvo_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (ret.0 as isize) > 32 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "ShellExecuteW falhou (código {})",
            ret.0 as isize
        )))
    }
}

fn normalizar_caminho_windows(s: &str) -> String {
    s.replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// Valida alvos lidos de `programas.json`: aceita só `shell:AppsFolder\...` ou `.lnk`
/// dentro de uma das pastas do Menu Iniciar, sem `..`.
pub fn alvo_permitido_do_disco(alvo: &str, raizes_menu: &[PathBuf]) -> bool {
    if alvo.is_empty() || alvo.chars().any(|c| c.is_control()) {
        return false;
    }
    if let Some(resto) = alvo.strip_prefix(PREFIXO_APPS_FOLDER) {
        return !resto.is_empty();
    }
    if alvo.contains("..") {
        return false;
    }
    let caminho = Path::new(alvo);
    if caminho
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return false;
    }
    let eh_lnk = caminho
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    if !eh_lnk {
        return false;
    }
    let alvo_norm = normalizar_caminho_windows(alvo);
    for raiz in raizes_menu {
        let raiz_norm = normalizar_caminho_windows(&raiz.to_string_lossy());
        if raiz_norm.is_empty() {
            continue;
        }
        let prefixo = format!("{raiz_norm}\\");
        if alvo_norm.starts_with(&prefixo) && alvo_norm.len() > prefixo.len() {
            return true;
        }
    }
    false
}

fn carregar_cache_disco(caminho: &Path, raizes_menu: &[PathBuf]) -> Vec<(String, String)> {
    let Ok(texto_json) = fs::read_to_string(caminho) else {
        return Vec::new();
    };
    let sem_bom = texto_json.strip_prefix('\u{FEFF}').unwrap_or(&texto_json);
    let Ok(cache) = serde_json::from_str::<CacheProgramas>(sem_bom) else {
        return Vec::new();
    };
    if cache.versao != VERSAO_CACHE {
        return Vec::new();
    }
    let filtrados: Vec<(String, String)> = cache
        .itens
        .into_iter()
        .filter(|(_, alvo)| alvo_permitido_do_disco(alvo, raizes_menu))
        .collect();
    catalogo::build_catalog(&filtrados)
}

fn gravar_atomico(caminho: &Path, dados: &[u8]) -> io::Result<()> {
    if let Some(pasta) = caminho.parent()
        && !pasta.as_os_str().is_empty()
    {
        fs::create_dir_all(pasta)?;
    }

    let nome_base = caminho
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("noclip.tmp");
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nome_tmp = format!("{nome_base}.{}.{seq}.tmp", std::process::id());
    let temporario = caminho.with_file_name(nome_tmp);

    let resultado = (|| -> io::Result<()> {
        let mut arquivo = fs::File::create(&temporario)?;
        arquivo.write_all(dados)?;
        arquivo.flush()?;
        arquivo.sync_all()?;
        drop(arquivo);
        fs::rename(&temporario, caminho)?;
        Ok(())
    })();

    if resultado.is_err() {
        let _ = fs::remove_file(&temporario);
    }

    resultado
}

fn salvar_cache_disco(caminho: &Path, itens: &[(String, String)]) -> io::Result<()> {
    let cache = CacheProgramas {
        versao: VERSAO_CACHE,
        itens: itens.to_vec(),
    };
    let json = serde_json::to_string_pretty(&cache)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    gravar_atomico(caminho, json.as_bytes())
}

struct EstadoCatalogo {
    apps: Vec<(String, String)>,
    pronto: bool,
    carregando: bool,
}

struct Compartilhado {
    estado: Mutex<EstadoCatalogo>,
    pronto_cv: Condvar,
    caminho_cache: PathBuf,
    leitor: LeitorCatalogo,
}

/// Catálogo de programas instalados com leitura em segundo plano e cache em `programas.json`.
pub struct Programas {
    shared: Arc<Compartilhado>,
    opener: AbridorAlvo,
}

impl Programas {
    /// Cria o gerenciador usando `pasta_cache/programas.json`, `shell:AppsFolder` com reserva
    /// no Menu Iniciar e abertura real via `ShellExecuteW`.
    pub fn new(pasta_cache: PathBuf) -> Self {
        let leitor: LeitorCatalogo =
            Arc::new(|| entradas_ou_atalhos(apps_folder_entries(), &raizes_menu_iniciar()));
        Self::with_hooks(
            pasta_cache,
            raizes_menu_iniciar(),
            leitor,
            Arc::new(abrir_alvo_real),
        )
    }

    /// Construtor com leitor, raízes do Menu Iniciar e abridor trocáveis para testes.
    pub fn with_hooks(
        pasta_cache: PathBuf,
        raizes_menu: Vec<PathBuf>,
        leitor: LeitorCatalogo,
        opener: AbridorAlvo,
    ) -> Self {
        let caminho_cache = pasta_cache.join(ARQUIVO_CACHE);
        let inicial = carregar_cache_disco(&caminho_cache, &raizes_menu);
        let pronto = !inicial.is_empty();
        Self {
            shared: Arc::new(Compartilhado {
                estado: Mutex::new(EstadoCatalogo {
                    apps: inicial,
                    pronto,
                    carregando: false,
                }),
                pronto_cv: Condvar::new(),
                caminho_cache,
                leitor,
            }),
            opener,
        }
    }

    /// Lê o catálogo em uma thread própria (`NoclipApps`), sem bloquear quem chama.
    pub fn load_apps(&self) {
        {
            let mut st = self.shared.estado.lock().unwrap_or_else(|e| e.into_inner());
            if st.carregando {
                return;
            }
            st.carregando = true;
        }

        let shared = Arc::clone(&self.shared);
        let spawned = std::thread::Builder::new()
            .name("NoclipApps".to_owned())
            .spawn(move || {
                struct Finalizador(Arc<Compartilhado>);
                impl Drop for Finalizador {
                    fn drop(&mut self) {
                        let mut st = self.0.estado.lock().unwrap_or_else(|e| e.into_inner());
                        st.carregando = false;
                        st.pronto = true;
                        self.0.pronto_cv.notify_all();
                    }
                }
                let _fin = Finalizador(Arc::clone(&shared));

                let entries = (shared.leitor)();
                let catalog = catalogo::build_catalog(&entries);
                if !catalog.is_empty() {
                    // Vale na memória antes de gravar: um disco lento não atrasa quem espera.
                    let mudou = {
                        let mut st = shared.estado.lock().unwrap_or_else(|e| e.into_inner());
                        let mudou = st.apps != catalog;
                        st.apps.clone_from(&catalog);
                        st.pronto = true;
                        shared.pronto_cv.notify_all();
                        mudou
                    };
                    if mudou {
                        let _ = salvar_cache_disco(&shared.caminho_cache, &catalog);
                    }
                }
            });

        if spawned.is_err() {
            let mut st = self.shared.estado.lock().unwrap_or_else(|e| e.into_inner());
            st.carregando = false;
            st.pronto = true;
            self.shared.pronto_cv.notify_all();
        }
    }

    /// Aguarda a carga em segundo plano terminar (útil em testes e exemplos).
    pub fn wait_background(&self, timeout: Duration) -> bool {
        let limite = Instant::now() + timeout;
        let mut st = self.shared.estado.lock().unwrap_or_else(|e| e.into_inner());
        while st.carregando {
            let restante = limite.saturating_duration_since(Instant::now());
            if restante.is_zero() {
                return false;
            }
            let (novo_st, res) = self
                .shared
                .pronto_cv
                .wait_timeout(st, restante)
                .unwrap_or_else(|e| e.into_inner());
            st = novo_st;
            if res.timed_out() && st.carregando {
                return false;
            }
        }
        true
    }

    fn esperar_pronto(&self, timeout: Duration) -> bool {
        let ja_pronto = {
            let st = self.shared.estado.lock().unwrap_or_else(|e| e.into_inner());
            st.pronto
        };
        if ja_pronto {
            return true;
        }
        self.load_apps();
        let limite = Instant::now() + timeout;
        let mut st = self.shared.estado.lock().unwrap_or_else(|e| e.into_inner());
        while !st.pronto {
            let restante = limite.saturating_duration_since(Instant::now());
            if restante.is_zero() {
                return false;
            }
            let (novo_st, res) = self
                .shared
                .pronto_cv
                .wait_timeout(st, restante)
                .unwrap_or_else(|e| e.into_inner());
            st = novo_st;
            if res.timed_out() && !st.pronto {
                return false;
            }
        }
        true
    }

    fn catalog(&self) -> Vec<(String, String)> {
        let _ = self.esperar_pronto(PRAZO_CATALOGO_PADRAO);
        let st = self.shared.estado.lock().unwrap_or_else(|e| e.into_inner());
        st.apps.clone()
    }

    /// Lista os nomes do catálogo ordenados por `fold_janelas`.
    pub fn app_names(&self, timeout: Option<Duration>) -> Vec<String> {
        if let Some(prazo) = timeout
            && !self.esperar_pronto(prazo)
        {
            return Vec::new();
        }
        let mut nomes: Vec<String> = self.catalog().into_iter().map(|(nome, _)| nome).collect();
        nomes.sort_by_cached_key(|n| texto::fold_janelas(n));
        nomes
    }

    /// Procura o melhor aplicativo correspondente no catálogo.
    pub fn find_app(&self, name: &str) -> Option<String> {
        let cat = self.catalog();
        catalogo::best_match(name, &cat)
    }

    /// Abre um item do catálogo e devolve o nome dele, ou `None`.
    pub fn open_app(&self, name: &str) -> Option<String> {
        let cat = self.catalog();
        let found = catalogo::best_match(name, &cat)?;
        let target = cat
            .iter()
            .find(|(n, _)| n == &found)
            .map(|(_, t)| t.as_str())?;
        if (self.opener)(target).is_ok() {
            Some(found)
        } else {
            None
        }
    }

    /// Abre um endereço `http`/`https` aprovado por `valid_url`.
    pub fn open_url(&self, url: &str) -> bool {
        if !descrever::valid_url(url) {
            return false;
        }
        (self.opener)(url).is_ok()
    }
}
