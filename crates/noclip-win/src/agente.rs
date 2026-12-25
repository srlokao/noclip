//! Claude Code e Codex trabalhando em segundo plano, um por vez, só nas pastas liberadas.

use crate::{
    claude::{ErroCli, classificar_erro_cli, find_claude_exe},
    codex::find_codex_exe,
    processo::{Processo, Recebido},
};
use noclip_core::{
    agente::{self, Agente, Agentes, AvisoAgente, Pasta, PedidoAgente},
    cancelamento::Cancelamento,
    contrato::{Event, Icon},
    estado::gravar_atomico,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env, fs,
    path::{Component, Path, PathBuf, Prefix},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

const ARQUIVO: &str = "agentes.json";
/// Só para o laço respirar: o agente pode passar muito tempo calado num teste longo.
const ESPERA: Duration = Duration::from_secs(60);
const MAX_RESUMO: usize = 1500;
const MAX_SESSOES: usize = 40;

const PRAZO_BUSCA: Duration = Duration::from_millis(1500);
const FUNDO_BUSCA: usize = 5;
const MAX_ACHADAS: usize = 5;
const PULAR: [&str; 12] = [
    "node_modules",
    "target",
    "dist",
    "build",
    "appdata",
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "users",
    "venv",
    "__pycache__",
];

pub struct OpcoesAgentes {
    pub pasta_dados: PathBuf,
    /// A IA escolhida no menu, quando ela também programa.
    pub preferido: Option<Agente>,
    pub achar_exe: fn(Agente) -> Option<PathBuf>,
    /// Onde procurar uma pasta pelo nome.
    pub raizes: Vec<PathBuf>,
    /// Nada aqui dentro pode ser liberado.
    pub fechadas: Vec<PathBuf>,
    /// Largas demais: nem elas nem o que está acima.
    pub largas: Vec<PathBuf>,
}

impl OpcoesAgentes {
    pub fn reais(pasta_dados: PathBuf, preferido: Option<Agente>) -> Self {
        let var = |nome: &str| {
            env::var_os(nome)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let mut raizes = Vec::new();
        let mut fechadas: Vec<PathBuf> = [
            "SystemRoot",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramData",
        ]
        .into_iter()
        .filter_map(var)
        .collect();
        fechadas.push(pasta_dados.clone());
        let mut largas = Vec::new();
        if let Some(casa) = var("USERPROFILE") {
            for nome in ["AppData", ".claude", ".codex", ".ssh", ".aws", ".gnupg"] {
                fechadas.push(casa.join(nome));
            }
            for base in [casa.clone(), casa.join("OneDrive")] {
                for nome in ["Desktop", "Documents", "Downloads", "Documentos"] {
                    largas.push(base.join(nome));
                }
            }
            raizes.push(casa);
        }
        raizes.extend(('C'..='Z').map(|l| PathBuf::from(format!("{l}:\\"))));
        Self {
            pasta_dados,
            preferido,
            achar_exe,
            raizes,
            fechadas,
            largas,
        }
    }
}

fn achar_exe(quem: Agente) -> Option<PathBuf> {
    match quem {
        Agente::Claude => find_claude_exe(),
        Agente::Codex => find_codex_exe(),
    }
}

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Atual {
    quem: Agente,
    pasta: PathBuf,
    desde: Instant,
    passo: String,
    cancel: Cancelamento,
}

#[derive(Clone)]
struct Sessao {
    quem: Agente,
    pasta: String,
    id: String,
}

#[derive(Default)]
struct Estado {
    atual: Option<Atual>,
    /// Frase sobre o último trabalho, para a IA responder "como ficou?".
    ultimo: String,
    pastas: Vec<PathBuf>,
    sessoes: Vec<Sessao>,
    fechado: bool,
}

struct Interno {
    opcoes: OpcoesAgentes,
    emit: Box<dyn Fn(Event) + Send + Sync>,
    estado: Mutex<Estado>,
    livre: Condvar,
}

/// Os agentes do Noclip. As cópias falam do mesmo.
#[derive(Clone)]
pub struct Central(Arc<Interno>);

fn texto(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Caminho de verdade, sem atalhos no meio e sem o prefixo `\\?\`.
fn real(p: &Path) -> Option<PathBuf> {
    let p = fs::canonicalize(p).ok().filter(|p| p.is_dir())?;
    let t = texto(&p);
    if let Some(rede) = t.strip_prefix(r"\\?\UNC\") {
        return Some(PathBuf::from(format!(r"\\{rede}")));
    }
    Some(t.strip_prefix(r"\\?\").map(PathBuf::from).unwrap_or(p))
}

/// Só letras e números: "Minha Loja", "minha-loja" e "minha_loja" são o mesmo nome.
fn chave(nome: &str) -> String {
    nome.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn chave_de(p: &Path) -> String {
    p.file_name()
        .map(|n| chave(&n.to_string_lossy()))
        .unwrap_or_default()
}

impl Central {
    pub fn nova(opcoes: OpcoesAgentes, emit: Box<dyn Fn(Event) + Send + Sync>) -> Self {
        let mut estado = Estado::default();
        let dados = fs::read(opcoes.pasta_dados.join(ARQUIVO))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .unwrap_or_default();
        for p in dados["pastas"].as_array().into_iter().flatten() {
            estado.pastas.extend(p.as_str().map(PathBuf::from));
        }
        for s in dados["conversas"].as_array().into_iter().flatten() {
            if let (Some(quem), Some(pasta), Some(id)) = (
                s["agente"].as_str().and_then(Agente::de_nome),
                s["pasta"].as_str(),
                s["id"].as_str(),
            ) {
                estado.sessoes.push(Sessao {
                    quem,
                    pasta: pasta.into(),
                    id: id.into(),
                });
            }
        }
        Self(Arc::new(Interno {
            opcoes,
            emit,
            estado: Mutex::new(estado),
            livre: Condvar::new(),
        }))
    }

    pub fn ocupada(&self) -> bool {
        travar(&self.0.estado).atual.is_some()
    }

    /// Manda parar. O aviso `Parou` chega quando o programa tiver fechado.
    pub fn mandar_parar(&self) -> bool {
        let cancel = travar(&self.0.estado)
            .atual
            .as_ref()
            .map(|a| a.cancel.clone());
        cancel.inspect(Cancelamento::cancelar).is_some()
    }

    /// Para o que estiver rodando e não aceita mais nada. `false` se passou do prazo.
    pub fn encerrar(&self, prazo: Duration) -> bool {
        travar(&self.0.estado).fechado = true;
        self.mandar_parar();
        let g = travar(&self.0.estado);
        let (g, _) = self
            .0
            .livre
            .wait_timeout_while(g, prazo, |e| e.atual.is_some())
            .unwrap_or_else(PoisonError::into_inner);
        g.atual.is_none()
    }

    fn gravar(&self, e: &Estado) {
        let dados = json!({
            "pastas": e.pastas.iter().map(|p| texto(p)).collect::<Vec<_>>(),
            "conversas": e.sessoes.iter().map(|s| json!({
                "agente": s.quem.nome(), "pasta": s.pasta, "id": s.id,
            })).collect::<Vec<_>>(),
        });
        // Sem gravar, a pergunta volta na próxima abertura. Nada mais se perde.
        let _ = gravar_atomico(
            &self.0.opcoes.pasta_dados.join(ARQUIVO),
            dados.to_string().as_bytes(),
        );
    }

    fn proibida(&self, p: &Path) -> bool {
        let o = &self.0.opcoes;
        let raiz = !p.components().any(|c| matches!(c, Component::Normal(_)));
        let rede = matches!(
            p.components().next(),
            Some(Component::Prefix(x)) if !matches!(x.kind(), Prefix::Disk(_))
        );
        raiz || rede
            || o.fechadas
                .iter()
                .any(|f| agente::dentro(f, &texto(p)) || agente::dentro(p, &texto(f)))
            || o.largas.iter().any(|l| agente::dentro(p, &texto(l)))
    }

    fn conferir(&self, p: PathBuf) -> Pasta {
        if self.proibida(&p) {
            Pasta::Proibida
        } else {
            Pasta::Achada(p)
        }
    }

    /// Por níveis, as pastas com esse nome. As mais rasas primeiro.
    fn procurar(&self, nome: &str) -> Vec<PathBuf> {
        let fim = Instant::now() + PRAZO_BUSCA;
        let mut fila: VecDeque<(PathBuf, usize)> = self
            .0
            .opcoes
            .raizes
            .iter()
            .map(|r| (r.clone(), 0))
            .collect();
        let mut achadas: Vec<PathBuf> = Vec::new();
        while let Some((dir, fundo)) = fila.pop_front() {
            if Instant::now() >= fim || achadas.len() >= MAX_ACHADAS {
                break;
            }
            for item in fs::read_dir(&dir).into_iter().flatten().flatten() {
                // Um atalho de pasta aparece como link, não como pasta.
                if !item.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let (p, n) = (item.path(), item.file_name());
                let n = n.to_string_lossy().to_lowercase();
                if n.starts_with(['.', '$']) || PULAR.contains(&n.as_str()) {
                    continue;
                }
                if chave(&n) == nome {
                    if !achadas.contains(&p) && !self.proibida(&p) {
                        achadas.push(p)
                    }
                } else if fundo + 1 < FUNDO_BUSCA {
                    fila.push_back((p, fundo + 1))
                }
            }
        }
        achadas
    }

    fn anotar_sessao(&self, quem: Agente, pasta: &Path, id: &str) {
        let pasta = texto(pasta);
        let mut e = travar(&self.0.estado);
        e.sessoes.retain(|s| s.quem != quem || s.pasta != pasta);
        e.sessoes.push(Sessao {
            quem,
            pasta,
            id: id.into(),
        });
        let sobra = e.sessoes.len().saturating_sub(MAX_SESSOES);
        e.sessoes.drain(..sobra);
        self.gravar(&e);
    }

    fn passo(&self, quem: Agente, (texto, icone): (String, Icon)) {
        {
            let mut e = travar(&self.0.estado);
            let Some(atual) = e.atual.as_mut().filter(|a| a.passo != texto) else {
                return;
            };
            atual.passo.clone_from(&texto);
        }
        (self.0.emit)(Event::Agente(AvisoAgente::Andando { quem, texto, icone }));
    }

    /// A thread do agente, do começo ao aviso final.
    fn trabalhar(&self, pedido: &PedidoAgente, exe: &Path, cancel: &Cancelamento) {
        let sessao = pedido.continuar.then(|| {
            let pasta = texto(&pedido.pasta);
            travar(&self.0.estado)
                .sessoes
                .iter()
                .find(|s| s.quem == pedido.quem && s.pasta == pasta)
                .map(|s| s.id.clone())
        });
        let sessao = sessao.flatten();
        let mut fim = self.conversar(pedido, exe, sessao.as_deref(), cancel);
        if sessao.is_some() && matches!(fim, Fim::NaoComecou(_)) {
            // A conversa guardada não existe mais: começa outra.
            fim = self.conversar(pedido, exe, None, cancel);
        }
        let titulo = pedido.quem.titulo();
        let (ok, texto_final) = match fim {
            _ if cancel.cancelado() => (false, "parado pela pessoa".to_owned()),
            Fim::Pronto(t) if t.trim().is_empty() => (true, format!("O {titulo} terminou.")),
            Fim::Pronto(t) => (true, t),
            Fim::NaoComecou(e) | Fim::Falhou(e) => (false, e),
        };
        {
            let mut e = travar(&self.0.estado);
            e.atual = None;
            let como = if ok { "terminou" } else { "não terminou" };
            e.ultimo = format!(
                "Último trabalho: {titulo} em {}, {como}: {}",
                pedido.pasta.display(),
                texto_final.chars().take(MAX_RESUMO).collect::<String>()
            );
        }
        self.0.livre.notify_all();
        let projeto = pedido.pasta.file_name().unwrap_or_default();
        (self.0.emit)(Event::Agente(if cancel.cancelado() {
            AvisoAgente::Parou
        } else {
            AvisoAgente::Terminou {
                ok,
                texto: format!(
                    "{titulo}, em {}: {}",
                    projeto.to_string_lossy(),
                    agente::resultado(&texto_final)
                ),
            }
        }));
    }

    fn conversar(
        &self,
        pedido: &PedidoAgente,
        exe: &Path,
        sessao: Option<&str>,
        cancel: &Cancelamento,
    ) -> Fim {
        let args = match pedido.quem {
            Agente::Claude => args_claude(pedido, sessao),
            Agente::Codex => args_codex(pedido, sessao),
        };
        let titulo = pedido.quem.titulo();
        let nao_abriu = || Fim::NaoComecou(format!("Não consegui abrir o {titulo}."));
        let Ok(proc) = Processo::iniciar(exe, &args, &pedido.pasta) else {
            return nao_abriu();
        };
        let fim = match pedido.quem {
            Agente::Claude => {
                let msg = json!({"type":"user","message":{"role":"user","content":pedido.texto}});
                if proc.enviar(&msg).is_err() {
                    return nao_abriu();
                }
                self.ouvir_claude(&proc, pedido, cancel)
            }
            Agente::Codex => {
                // Ele só começa quando a entrada fecha.
                proc.fechar_entrada();
                self.ouvir_codex(&proc, pedido, cancel)
            }
        };
        proc.encerrar();
        fim
    }

    fn ouvir_claude(&self, proc: &Processo, p: &PedidoAgente, cancel: &Cancelamento) -> Fim {
        let mut comecou = false;
        loop {
            let ev = match proc.receber(ESPERA, cancel) {
                Recebido::Mensagem(v) => v,
                Recebido::Prazo => continue,
                Recebido::Cancelado => return Fim::Falhou(String::new()),
                Recebido::Fim => return caiu(p.quem, comecou),
            };
            match ev["type"].as_str() {
                Some("assistant") => {
                    if !comecou {
                        comecou = true;
                        if let Some(id) = ev["session_id"].as_str() {
                            self.anotar_sessao(p.quem, &p.pasta, id)
                        }
                    }
                    for b in ev["message"]["content"].as_array().into_iter().flatten() {
                        if b["type"] == "tool_use" {
                            let nome = b["name"].as_str().unwrap_or_default();
                            self.passo(p.quem, agente::passo(nome, &b["input"]))
                        }
                    }
                }
                Some("control_request") => {
                    let r = &ev["request"];
                    let resposta = if r["subtype"] == "can_use_tool" {
                        let nome = r["tool_name"].as_str().unwrap_or_default();
                        let decisao = match agente::julgar(nome, &r["input"], &p.pasta, p.publicar)
                        {
                            Ok(()) => json!({"behavior":"allow","updatedInput":r["input"]}),
                            Err(m) => json!({"behavior":"deny","message":m}),
                        };
                        json!({"subtype":"success","request_id":ev["request_id"],"response":decisao})
                    } else {
                        json!({"subtype":"error","request_id":ev["request_id"],"error":"Sem suporte."})
                    };
                    // Se ele caiu, o próximo `receber` conta.
                    let _ = proc.enviar(&json!({"type":"control_response","response":resposta}));
                }
                Some("result") => {
                    let t = ev["result"].as_str().unwrap_or_default().to_owned();
                    if ev["is_error"] != true && ev["subtype"] == "success" {
                        return Fim::Pronto(t);
                    }
                    return falhou(p.quem, &format!("{t} {}", ev["errors"]), comecou);
                }
                _ => {}
            }
        }
    }

    fn ouvir_codex(&self, proc: &Processo, p: &PedidoAgente, cancel: &Cancelamento) -> Fim {
        let mut comecou = false;
        let mut final_ = String::new();
        loop {
            let ev = match proc.receber(ESPERA, cancel) {
                Recebido::Mensagem(v) => v,
                Recebido::Prazo => continue,
                Recebido::Cancelado => return Fim::Falhou(String::new()),
                Recebido::Fim => return caiu(p.quem, comecou),
            };
            let item = &ev["item"];
            match (ev["type"].as_str(), item["type"].as_str()) {
                (Some("thread.started"), _) => {
                    if let Some(id) = ev["thread_id"].as_str() {
                        self.anotar_sessao(p.quem, &p.pasta, id)
                    }
                }
                (Some("item.started"), Some("command_execution")) => {
                    comecou = true;
                    let c = item["command"].as_str().unwrap_or_default();
                    self.passo(p.quem, agente::passo_comando(c))
                }
                (Some("item.started" | "item.completed"), Some("file_change")) => {
                    comecou = true;
                    let c = item["changes"][0]["path"].as_str();
                    self.passo(p.quem, agente::passo_arquivo(c))
                }
                (Some("item.completed"), Some("agent_message")) => {
                    comecou = true;
                    final_ = item["text"].as_str().unwrap_or_default().to_owned()
                }
                (Some("turn.completed"), _) => return Fim::Pronto(final_),
                (Some("turn.failed"), _) => {
                    return falhou(p.quem, &ev["error"].to_string(), comecou);
                }
                _ => {}
            }
        }
    }
}

enum Fim {
    Pronto(String),
    /// Nada foi feito: dá para tentar de novo.
    NaoComecou(String),
    Falhou(String),
}

fn com(comecou: bool, frase: String) -> Fim {
    if comecou {
        Fim::Falhou(frase)
    } else {
        Fim::NaoComecou(frase)
    }
}

fn caiu(quem: Agente, comecou: bool) -> Fim {
    com(
        comecou,
        format!("O {} fechou antes de terminar.", quem.titulo()),
    )
}

fn falhou(quem: Agente, detalhe: &str, comecou: bool) -> Fim {
    let t = quem.titulo();
    match classificar_erro_cli(detalhe) {
        ErroCli::Cota => Fim::Falhou(format!(
            "A cota do {t} acabou. Dá para trocar de IA no menu."
        )),
        ErroCli::Login => Fim::Falhou(format!("Entre na sua conta do {t} e peça de novo.")),
        ErroCli::Outro => com(comecou, format!("O {t} teve um erro e parou.")),
    }
}

fn args_claude(p: &PedidoAgente, sessao: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        // Evita um modelo padrão mais caro.
        "--model",
        "sonnet",
        // Ignora ganchos gravados no projeto.
        "--setting-sources",
        "user",
        // Poupa contexto com habilidades instaladas.
        "--disable-slash-commands",
        // Toda ferramenta passa por `agente::julgar`, qualquer que seja a escolha da pessoa lá.
        "--permission-mode",
        "manual",
        "--permission-prompt-tool",
        "stdio",
        // Sem os conectores da pessoa: e-mail, agenda e navegador não são assunto daqui.
        "--strict-mcp-config",
        "--no-chrome",
        "--disallowedTools",
    ]
    .map(String::from)
    .into();
    a.push(agente::proibidas(p.publicar).join(","));
    if let Some(id) = sessao {
        a.extend(["--resume".into(), id.into()])
    }
    a
}

fn args_codex(p: &PedidoAgente, sessao: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = [
        "exec",
        "--json",
        "--skip-git-repo-check",
        "-s",
        "workspace-write",
        "-c",
        "approval_policy=\"never\"",
        "-c",
    ]
    .map(String::from)
    .into();
    a.push(format!(
        "sandbox_workspace_write.network_access={}",
        p.publicar
    ));
    a.extend(["-C".into(), texto(&p.pasta)]);
    if let Some(id) = sessao {
        a.extend(["resume".into(), "--".into(), id.into()])
    } else {
        a.push("--".into())
    }
    a.push(p.texto.clone());
    a
}

impl Agentes for Central {
    fn instalado(&mut self, quem: Agente) -> bool {
        (self.0.opcoes.achar_exe)(quem).is_some()
    }

    fn padrao(&mut self) -> Option<Agente> {
        let preferido = self.0.opcoes.preferido;
        preferido
            .into_iter()
            .chain(Agente::TODOS)
            .find(|&a| self.instalado(a))
    }

    fn achar_pasta(&mut self, nome: &str) -> Pasta {
        let nome = nome.trim().trim_matches(['"', '\'']).trim();
        let caminho = match (nome.strip_prefix('~'), env::var_os("USERPROFILE")) {
            (Some(resto), Some(casa)) => {
                PathBuf::from(casa).join(resto.trim_start_matches(['/', '\\']))
            }
            _ => PathBuf::from(nome),
        };
        if caminho.is_absolute() {
            return real(&caminho).map_or(Pasta::Nenhuma, |p| self.conferir(p));
        }
        // "Desktop\loja": procura "loja" e fica com as que terminam assim.
        let partes: Vec<String> = nome
            .split(['/', '\\'])
            .map(chave)
            .filter(|p| !p.is_empty())
            .collect();
        let Some(ultima) = partes.last() else {
            return Pasta::Nenhuma;
        };
        let serve = |p: &PathBuf| {
            let mut nomes = p.ancestors().map(chave_de);
            partes
                .iter()
                .rev()
                .all(|x| nomes.next().as_ref() == Some(x))
        };
        let liberadas: Vec<PathBuf> = travar(&self.0.estado)
            .pastas
            .iter()
            .filter(|p| serve(p) && p.is_dir())
            .cloned()
            .collect();
        let mut achadas = if liberadas.is_empty() {
            self.procurar(ultima)
        } else {
            liberadas
        };
        achadas.retain(serve);
        match (achadas.pop(), achadas.is_empty()) {
            (None, _) => Pasta::Nenhuma,
            (Some(p), true) => real(&p).map_or(Pasta::Nenhuma, |p| self.conferir(p)),
            (Some(p), false) => {
                achadas.push(p);
                Pasta::Varias(achadas)
            }
        }
    }

    fn liberada(&mut self, pasta: &Path) -> bool {
        let alvo = texto(pasta);
        travar(&self.0.estado)
            .pastas
            .iter()
            .any(|p| agente::dentro(p, &alvo))
    }

    fn liberar(&mut self, pasta: &Path) {
        if self.liberada(pasta) {
            return;
        }
        let mut e = travar(&self.0.estado);
        e.pastas.push(pasta.into());
        self.gravar(&e);
    }

    fn trabalhando(&mut self) -> bool {
        self.ocupada()
    }

    fn resumo(&mut self) -> String {
        let e = travar(&self.0.estado);
        let mut linhas = Vec::new();
        if let Some(a) = &e.atual {
            linhas.push(format!(
                "{} trabalhando há {} min em {}: {}",
                a.quem.titulo(),
                a.desde.elapsed().as_secs() / 60,
                a.pasta.display(),
                a.passo
            ));
        }
        if !e.ultimo.is_empty() {
            linhas.push(e.ultimo.clone());
        }
        if !e.pastas.is_empty() {
            let ultimas: Vec<_> = e.pastas.iter().rev().take(8).map(|p| texto(p)).collect();
            linhas.push(format!("Pastas liberadas: {}", ultimas.join("; ")));
        }
        linhas.join("\n")
    }

    fn iniciar(&mut self, pedido: PedidoAgente) -> Result<(), String> {
        let titulo = pedido.quem.titulo();
        let exe = (self.0.opcoes.achar_exe)(pedido.quem)
            .ok_or_else(|| format!("O {titulo} não está neste PC."))?;
        let cancel = Cancelamento::novo();
        let (quem, passo) = (pedido.quem, "Começando".to_owned());
        {
            let mut e = travar(&self.0.estado);
            if e.fechado || e.atual.is_some() {
                return Err("Já tem um agente trabalhando.".into());
            }
            e.atual = Some(Atual {
                quem,
                pasta: pedido.pasta.clone(),
                desde: Instant::now(),
                passo: passo.clone(),
                cancel: cancel.clone(),
            });
        }
        (self.0.emit)(Event::Agente(AvisoAgente::Andando {
            quem,
            texto: passo,
            icone: Icon::App,
        }));
        let central = self.clone();
        let aberta = thread::Builder::new()
            .name("NoclipAgente".into())
            .spawn(move || central.trabalhar(&pedido, &exe, &cancel));
        if aberta.is_err() {
            travar(&self.0.estado).atual = None;
            (self.0.emit)(Event::Agente(AvisoAgente::Parou));
            return Err(format!("Não consegui abrir o {titulo}."));
        }
        Ok(())
    }

    fn parar(&mut self) -> bool {
        self.mandar_parar()
    }
}

#[test]
fn opcoes_do_claude() {
    let pedido = PedidoAgente {
        quem: Agente::Claude,
        pasta: PathBuf::new(),
        texto: String::new(),
        publicar: false,
        continuar: false,
    };
    let args = args_claude(&pedido, None);
    assert!(args.windows(2).any(|a| a == ["--model", "sonnet"]));
    assert!(args.windows(2).any(|a| a == ["--setting-sources", "user"]));
    assert!(args.iter().any(|a| a == "--disable-slash-commands"));
}
