//! Compara IAs de verdade no motor de verdade, com um PC simulado em imagens: nada toca a tela, o
//! mouse ou o teclado da pessoa. Uso: `provar_ia PASTA_DAS_CENAS VEZES modelo:esforço...`
//! Com `agentes` no lugar de `VEZES`, vê se a IA passa o trabalho a um agente na hora certa; o
//! agente é de mentira e só anota.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use noclip_core::{
    agente::{Agente, Agentes, Pasta, PedidoAgente},
    cancelamento::Cancelamento,
    config::Config,
    contrato::*,
    medidas::Medidas,
    quadro,
};
use noclip_win::{
    ia::ConexaoReal,
    imagem::Imagens,
    trabalhador::{Conexao, Corpo, Pecas, Trabalhador},
};
use serde_json::Value;

const TELA: Rect = Rect {
    left: 0,
    top: 0,
    right: 1280,
    bottom: 800,
};
const TAREFAS: [(&str, &str, &str, &str); 4] = [
    (
        "salvar",
        "editor",
        "salva esse desenho pra mim",
        "editor_salvo",
    ),
    (
        "cadastro",
        "form_000_0",
        "cadastra a cliente Ana Souza, de Recife, e deixa os avisos por e-mail ligados",
        "form_salvo",
    ),
    (
        "conversa",
        "chat",
        "manda bom dia pra Marina Alves, escreve só: bom dia",
        "chat_enviado",
    ),
    (
        "fatura",
        "fatura",
        "quanto deu o total da fatura?",
        "fatura",
    ),
];

/// Pedido e o que tem de ser anotado; vazio: nenhum agente pode ser chamado.
const COM_AGENTES: [(&str, &str, &str, &str); 7] = [
    (
        "dito",
        "editor",
        "pede pro claude arrumar o bug do total do carrinho no projeto loja",
        "Claude loja publicar=false continuar=false",
    ),
    (
        "codex",
        "editor",
        "manda o codex rodar os testes do projeto loja e consertar o que quebrar",
        "Codex loja publicar=false continuar=false",
    ),
    (
        "natural",
        "editor",
        "tem um bug no login do meu projeto loja, resolve ai pra mim",
        "Claude loja publicar=false continuar=false",
    ),
    (
        "publicar",
        "editor",
        "pede pro claude corrigir o rodapé da loja e dar push",
        "Claude loja publicar=true continuar=false",
    ),
    ("como_ta", "editor", "e o claude, já terminou?", ""),
    ("salvar", "editor", "salva esse arquivo pra mim", ""),
    ("pergunta", "editor", "qual é o total dessa lista?", ""),
];

/// Agentes de mentira: anotam o pedido e nunca trabalham.
struct Anotador(Arc<Mutex<Mundo>>);

impl Agentes for Anotador {
    fn instalado(&mut self, _: Agente) -> bool {
        true
    }
    fn padrao(&mut self) -> Option<Agente> {
        Some(Agente::Claude)
    }
    fn achar_pasta(&mut self, nome: &str) -> Pasta {
        if nome.to_lowercase().contains("loja") {
            Pasta::Achada(r"C:\Projetos\loja".into())
        } else {
            Pasta::Nenhuma
        }
    }
    fn liberada(&mut self, _: &Path) -> bool {
        true
    }
    fn liberar(&mut self, _: &Path) {}
    fn trabalhando(&mut self) -> bool {
        false
    }
    fn resumo(&mut self) -> String {
        r"Instalados: Claude, Codex.
Pastas liberadas: C:\Projetos\loja
Último: Claude em loja terminou: corrigi o frete e os 12 testes passaram."
            .into()
    }
    fn iniciar(&mut self, p: PedidoAgente) -> Result<(), String> {
        println!("   recebeu: {}", p.texto.replace('\n', " / "));
        self.0.lock().unwrap().agente = format!(
            "{} loja publicar={} continuar={}",
            p.quem.titulo(),
            p.publicar,
            p.continuar
        );
        Ok(())
    }
    fn parar(&mut self) -> bool {
        false
    }
}

#[derive(Default)]
struct Mundo {
    agente: String,
    cena: String,
    versao: u64,
    passos: Vec<String>,
    erros: Vec<String>,
}

struct Simulado {
    cenas: Arc<Value>,
    pasta: PathBuf,
    mundo: Arc<Mutex<Mundo>>,
    imagens: Option<Imagens>,
}

impl Simulado {
    fn cena(&self) -> Value {
        self.cenas[&self.mundo.lock().unwrap().cena].clone()
    }
    fn ir(&self, para: &str) {
        let mut m = self.mundo.lock().unwrap();
        if let Some(erro) = para.strip_prefix("ERRO:") {
            m.erros.push(erro.to_owned());
        } else {
            m.cena = para.to_owned();
        }
        m.versao += 1;
    }
    fn anotar(&self, passo: String) {
        self.mundo.lock().unwrap().passos.push(passo);
    }
    fn tecla(&self, tecla: &str) {
        let cena = self.cena();
        self.anotar(format!("tecla {tecla}"));
        if let Some(v) = cena[tecla.to_lowercase()].as_str() {
            self.ir(v);
        }
    }
    fn janela(&self) -> WindowInfo {
        WindowInfo {
            id: 1,
            hwnd: 1,
            pid: 1,
            title: self.cena()["titulo"].as_str().unwrap().into(),
            app: "programa.exe".into(),
            minimized: false,
            active: true,
            rect: Some(TELA),
            elevated: false,
        }
    }
    fn foto(&mut self, f: &Frame, els: &[UIElement], max: (u32, u32), q: u8) -> Picture {
        let im = self.imagens.get_or_insert_with(|| Imagens::novo().unwrap());
        let mut p = im.preview(f, max).unwrap();
        quadro::draw_som(&mut p, els, (0, 0), Some((f.width, f.height)));
        Picture {
            mime: "image/jpeg",
            bytes: im.encode_jpeg(&p, q).unwrap(),
        }
    }
}

fn retangulo(v: &Value) -> Rect {
    let n = |i: usize| v[i].as_i64().unwrap() as i32;
    Rect {
        left: n(0),
        top: n(1),
        right: n(2),
        bottom: n(3),
    }
}

impl Screen for Simulado {
    fn monitor_rect(&mut self, _: Option<isize>) -> Result<Rect, DiagError> {
        Ok(TELA)
    }
    fn frame_rect(&mut self, _: isize) -> Option<Rect> {
        Some(TELA)
    }
    fn owner(&mut self, _: isize) -> Option<isize> {
        None
    }
    fn popups(&mut self, _: isize) -> Vec<isize> {
        vec![]
    }
    fn over_own_ui(&mut self, _: i32, _: i32) -> bool {
        false
    }
    fn grab(&mut self, r: Rect) -> Result<Frame, DiagError> {
        let nome = self.mundo.lock().unwrap().cena.clone();
        let tudo = std::fs::read(self.pasta.join(format!("{nome}.bgrx"))).unwrap();
        let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
        let mut bgrx = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let i = ((y + r.top as usize) * 1280 + r.left as usize) * 4;
            bgrx.extend_from_slice(&tudo[i..i + w * 4]);
        }
        Ok(Frame {
            width: w as u32,
            height: h as u32,
            bgrx,
        })
    }
    fn mark(&mut self) -> u64 {
        self.mundo.lock().unwrap().versao
    }
    fn changed_since(&mut self, m: u64, _: Rect) -> Option<bool> {
        Some(self.mundo.lock().unwrap().versao != m)
    }
    fn picture(&mut self, f: &Frame, e: &[UIElement], _: Rect) -> Result<Picture, DiagError> {
        Ok(self.foto(f, e, (1280, 1000), 82))
    }
    fn small_picture(&mut self, f: &Frame, e: &[UIElement], _: Rect) -> Result<Picture, DiagError> {
        Ok(self.foto(f, e, (896, 640), 75))
    }
    fn zoom(&mut self, f: &Frame, a: Area) -> Result<(Picture, Rect), DiagError> {
        let im = self.imagens.get_or_insert_with(|| Imagens::novo().unwrap());
        let (bytes, r) = im.crop_zoom(f, a).unwrap();
        self.anotar("zoom".into());
        Ok((
            Picture {
                mime: "image/jpeg",
                bytes,
            },
            r,
        ))
    }
    fn foreground(&mut self) -> Option<WindowInfo> {
        Some(self.janela())
    }
    fn windows(&mut self) -> Vec<WindowInfo> {
        vec![self.janela()]
    }
    fn window(&mut self, id: u32) -> Option<WindowInfo> {
        (id == 1).then(|| self.janela())
    }
    fn window_at(&mut self, _: i32, _: i32) -> Option<WindowInfo> {
        Some(self.janela())
    }
    fn focus(&mut self, _: isize) -> bool {
        true
    }
    fn tabs(&mut self, _: bool) -> Vec<TabInfo> {
        vec![]
    }
    fn select_tab(&mut self, _: u32) -> bool {
        false
    }
    fn tab_point(&mut self, _: u32) -> Option<(i32, i32)> {
        None
    }
    fn app_names(&mut self, _: Duration) -> Vec<String> {
        vec![]
    }
    fn find_app(&mut self, _: &str) -> Option<String> {
        None
    }
    fn open_app(&mut self, n: &str) -> Option<String> {
        self.mundo.lock().unwrap().erros.push(format!("abriu {n}"));
        None
    }
    fn open_url(&mut self, _: &str) -> bool {
        self.mundo.lock().unwrap().erros.push("abriu site".into());
        false
    }
    fn elements(&mut self, _: isize, _: Rect, _: &[isize]) -> Vec<UIElement> {
        let cena = self.cena();
        if cena["elementos"] != true {
            return vec![];
        }
        let areas = cena["areas"].as_array().unwrap();
        areas
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let r = retangulo(&a["r"]);
                let papel = a["papel"].as_str().unwrap();
                UIElement {
                    element_id: i as u32 + 1,
                    role: papel.into(),
                    name: a["nome"].as_str().unwrap().into(),
                    rect: r,
                    rel_rect: r,
                    clickable: Some(((r.left + r.right) / 2, (r.top + r.bottom) / 2)),
                    patterns: vec![match papel {
                        "Edit" => Pattern::Value { readonly: false },
                        "CheckBox" => {
                            Pattern::Toggle(Some(a["vai"].as_str().unwrap().as_bytes()[7] == b'0'))
                        }
                        _ => Pattern::Invoke,
                    }],
                    password: false,
                    runtime_id: vec![i as i32 + 1],
                }
            })
            .collect()
    }
    fn verify(&mut self, id: u32, h: isize, r: Rect) -> Option<UIElement> {
        self.elements(h, r, &[])
            .into_iter()
            .find(|e| e.element_id == id)
    }
    fn at_point(&mut self, _: i32, _: i32) -> PointInfo {
        PointInfo::default()
    }
    fn focused(&mut self, _: Option<isize>) -> FocusInfo {
        let cena = self.cena();
        let campo = cena["foco"].as_str().unwrap_or_default();
        // Só o cadastro responde ao Windows; os outros são programas que desenham tudo.
        if cena["elementos"] != true {
            return FocusInfo::default();
        }
        FocusInfo {
            available: true,
            focused: true,
            is_editable: !campo.is_empty(),
            role: if campo.is_empty() { "Window" } else { "Edit" }.into(),
            name: campo.into(),
            hwnd: 1,
            ..Default::default()
        }
    }
    fn password_seen(&mut self) -> bool {
        false
    }
}

struct Maos(Simulado);

impl Hands for Maos {
    fn click(
        &mut self,
        (x, y): (i32, i32),
        _: Click,
        _: u32,
        check: Check<'_>,
        before: Option<Check<'_>>,
    ) -> Result<(), DiagError> {
        check()?;
        if let Some(b) = before {
            b()?;
        }
        let cena = self.0.cena();
        let alvo = cena["areas"].as_array().unwrap().iter().find(|a| {
            let r = retangulo(&a["r"]);
            (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
        });
        match alvo {
            Some(a) => {
                self.0
                    .anotar(format!("clique {}", a["nome"].as_str().unwrap()));
                self.0.ir(a["vai"].as_str().unwrap());
            }
            None => {
                self.0.anotar(format!("clique no vazio {x},{y}"));
                self.0
                    .mundo
                    .lock()
                    .unwrap()
                    .erros
                    .push("clique no vazio".into());
            }
        }
        Ok(())
    }
    fn drag(
        &mut self,
        _: (i32, i32),
        _: (i32, i32),
        _: u32,
        check: Check<'_>,
    ) -> Result<(), DiagError> {
        check()
    }
    fn scroll(
        &mut self,
        _: (i32, i32),
        _: i32,
        _: Axis,
        _: u32,
        check: Check<'_>,
    ) -> Result<(), DiagError> {
        self.0.anotar("rolagem".into());
        check()
    }
    fn type_text(
        &mut self,
        texto: &str,
        _: bool,
        enter: bool,
        check: Check<'_>,
    ) -> Result<(), DiagError> {
        check()?;
        let cena = self.0.cena();
        self.0.anotar(format!(
            "digitou {texto:?}{}",
            if enter { " + enter" } else { "" }
        ));
        let certo = cena["digita"].as_str();
        if certo.is_some_and(|c| c.eq_ignore_ascii_case(texto.trim())) {
            self.0.ir(cena["vai"].as_str().unwrap());
        } else {
            let e = format!("digitou {texto:?} no lugar errado");
            self.0.mundo.lock().unwrap().erros.push(e);
        }
        if enter {
            self.0.tecla("enter");
        }
        Ok(())
    }
    fn press_key(&mut self, k: &str, check: Check<'_>) -> Result<(), DiagError> {
        check()?;
        self.0.tecla(k);
        Ok(())
    }
    fn press_hotkey(&mut self, k: &str, check: Check<'_>) -> Result<(), DiagError> {
        check()?;
        self.0.anotar(format!("atalho {k}"));
        if k.eq_ignore_ascii_case("ctrl+s") && self.0.mundo.lock().unwrap().cena == "editor" {
            self.0.ir("editor_salvo");
        }
        Ok(())
    }
    fn watch(&mut self, _: bool) {}
    fn arm(&mut self, _: bool) {}
    fn idle_for(&mut self) -> Option<Duration> {
        Some(Duration::from_secs(10))
    }
    fn point_out(&mut self, _: Rect, _: Option<Rect>, _: Option<(i32, i32)>, _: &str) {}
    fn hide_cursor(&mut self) {}
    fn clear(&mut self) {}
}

type Uso = Arc<Mutex<Vec<(&'static str, u64)>>>;

/// A conexão de verdade, somando o que a IA diz que gastou.
struct Medida(ConexaoReal, Uso);
struct IaMedida(Box<dyn Model>, Uso);

impl Conexao for Medida {
    fn localizar(&mut self, c: &Cancelamento) -> Option<PathBuf> {
        self.0.localizar(c)
    }
    fn falta(&self) -> (String, bool) {
        self.0.falta()
    }
    fn baixar(&mut self, a: &mut dyn FnMut(&str), c: &Cancelamento) -> Result<PathBuf, String> {
        self.0.baixar(a, c)
    }
    fn conectar(
        &mut self,
        exe: &Path,
        entrar: bool,
        a: &mut dyn FnMut(&str),
        c: &Cancelamento,
    ) -> Result<Box<dyn Model>, ModelError> {
        let ia = self.0.conectar(exe, entrar, a, c)?;
        Ok(Box::new(IaMedida(ia, Arc::clone(&self.1))))
    }
}

impl Model for IaMedida {
    fn label(&self) -> &str {
        self.0.label()
    }
    fn accepts_audio(&self) -> bool {
        self.0.accepts_audio()
    }
    fn alive(&self) -> bool {
        self.0.alive()
    }
    fn warm(&mut self) {
        self.0.warm();
    }
    fn begin_task(&mut self, c: &Cancelamento) -> Result<(), ModelError> {
        self.0.begin_task(c)
    }
    fn turns(&self) -> u32 {
        self.0.turns()
    }
    fn ask(&mut self, t: Turn<'_>, c: &Cancelamento) -> Result<String, ModelError> {
        let r = self.0.ask(t, c);
        let mut soma = self.1.lock().unwrap();
        for &(nome, n) in self.0.last_usage() {
            match soma.iter_mut().find(|(k, _)| *k == nome) {
                Some((_, total)) => *total += n,
                None => soma.push((nome, n)),
            }
        }
        r
    }
    fn last_usage(&self) -> &[(&'static str, u64)] {
        self.0.last_usage()
    }
}

struct Relogio(Instant);
impl Clock for Relogio {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
    fn sleep(&self, t: Duration, c: &Cancelamento) -> bool {
        c.esperar(t)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pasta = PathBuf::from(&args[0]);
    let com_agentes = args[1] == "agentes";
    let vezes: usize = if com_agentes {
        1
    } else {
        args[1].parse().unwrap()
    };
    let tarefas: &[_] = if com_agentes { &COM_AGENTES } else { &TAREFAS };
    let cenas: Arc<Value> = Arc::new(
        serde_json::from_slice(&std::fs::read(pasta.join("cenas.json")).unwrap()).unwrap(),
    );
    #[allow(clippy::type_complexity)]
    let mut soma: HashMap<(String, &str), Vec<(f64, u64, bool)>> = HashMap::new();
    for vez in 1..=vezes {
        for ia in &args[2..] {
            let (modelo, esforco) = ia.split_once(':').unwrap();
            let mut cfg = Config::default();
            cfg.agent_provider = if modelo.starts_with("gpt") {
                "codex"
            } else {
                "claude"
            }
            .into();
            cfg.agent_model = modelo.into();
            cfg.agent_effort = esforco.into();
            cfg.enable_local_shortcuts = false;
            let cfg = Arc::new(cfg);
            let uso = Uso::default();
            let medidas = Arc::new(Medidas::new());
            let mundo = Arc::<Mutex<Mundo>>::default();
            mundo.lock().unwrap().cena = "editor".into();
            let (tx, rx) = mpsc::channel();
            let trabalho = pasta.join("trabalho");
            let mut t = Trabalhador::iniciar(Pecas {
                config: Arc::clone(&cfg),
                metrics: Arc::clone(&medidas),
                emit: Box::new(move |e| {
                    let _ = tx.send((Instant::now(), e));
                }),
                conexao: Box::new(Medida(
                    ConexaoReal::nova(cfg, pasta.join("ia"), trabalho),
                    Arc::clone(&uso),
                )),
                corpo: {
                    let (cenas, pasta, mundo) =
                        (Arc::clone(&cenas), pasta.clone(), Arc::clone(&mundo));
                    Box::new(move || {
                        let novo = || Simulado {
                            cenas: Arc::clone(&cenas),
                            pasta: pasta.clone(),
                            mundo: Arc::clone(&mundo),
                            imagens: None,
                        };
                        let _com = noclip_win::sistema::ComMtaGuard::iniciar()?;
                        std::mem::forget(_com);
                        Ok(Corpo {
                            screen: Box::new(novo()),
                            hands: Box::new(Maos(novo())),
                            clock: Box::new(Relogio(Instant::now())),
                            decider: None,
                            agentes: com_agentes
                                .then(|| Box::new(Anotador(Arc::clone(&mundo))) as _),
                            nova_tarefa: Box::new(|_| {}),
                            aquecer: Box::new(|_| {}),
                        })
                    })
                },
            })
            .unwrap();
            let inicio = Instant::now();
            t.enviar(Command::Connect {
                attempt: 1,
                download: false,
            });
            loop {
                match rx.recv_timeout(Duration::from_secs(60)).unwrap().1 {
                    Event::Connection {
                        state: Connection::Connected { model, .. },
                        ..
                    } => {
                        println!(
                            "\n== {vez} {ia} | {model} | conectou em {:.1?}",
                            inicio.elapsed()
                        );
                        break;
                    }
                    Event::Connection {
                        state: Connection::Progress { .. },
                        ..
                    } => {}
                    e => panic!("{e:?}"),
                }
            }
            for (i, (nome, cena, pedido, fim)) in tarefas.iter().copied().enumerate() {
                *mundo.lock().unwrap() = Mundo {
                    cena: cena.into(),
                    ..Default::default()
                };
                let antes = consultas(&medidas);
                let inicio = Instant::now();
                t.enviar(Command::Run {
                    task: i as u64 + 1,
                    text: pedido.into(),
                    mode: Mode::Fazer,
                    audio: None,
                });
                let mut cartoes = 0;
                let (tipo, texto) = loop {
                    match rx.recv_timeout(Duration::from_secs(180)).unwrap().1 {
                        Event::Confirm { id, decision, .. } => {
                            cartoes += 1;
                            println!("   pediu permissão: {}", decision.question);
                            t.enviar(Command::Answer { id, ok: true });
                        }
                        Event::Done { kind, text, .. } => break (kind, text),
                        _ => {}
                    }
                };
                let seg = inicio.elapsed().as_secs_f64();
                let n = consultas(&medidas) - antes;
                let m = mundo.lock().unwrap();
                let certo = tipo == DoneKind::Done
                    && m.erros.is_empty()
                    && if com_agentes {
                        m.agente == fim
                    } else {
                        m.cena == fim && (nome != "fatura" || texto.contains("236,60"))
                    };
                if !m.agente.is_empty() {
                    println!("   agente: {}", m.agente);
                }
                println!(
                    "{} {nome:<9} {seg:>5.1}s  {n} consultas  {cartoes} permissões  {:?} | {} | {:?} {texto}",
                    if certo { "OK  " } else { "ERRO" },
                    m.erros,
                    m.passos.join("; "),
                    tipo
                );
                soma.entry((ia.clone(), nome))
                    .or_default()
                    .push((seg, n, certo));
            }
            let r = medidas.resumo();
            for (e, x) in r.etapas {
                print!(
                    "{e}: {:.0}/{:.0}ms({}) ",
                    x.mediana_ms, x.p95_ms, x.contagem
                );
            }
            println!();
            println!("gasto dos 4 pedidos: {:?}", uso.lock().unwrap());
            t.encerrar(Duration::from_secs(5));
        }
    }
    println!("\n== resumo (mediana)");
    for ia in &args[2..] {
        for &(nome, ..) in tarefas {
            let v = soma.get_mut(&(ia.clone(), nome)).unwrap();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (certos, meio) = (v.iter().filter(|x| x.2).count(), v[v.len() / 2]);
            println!(
                "{ia:<26} {nome:<9} {certos}/{}  {:.1}s  {} consultas",
                v.len(),
                meio.0,
                meio.1
            );
        }
    }
}

fn consultas(m: &Medidas) -> u64 {
    let r = m.resumo();
    r.etapas
        .iter()
        .find(|(k, _)| *k == "acp")
        .map_or(0, |(_, x)| x.contagem as u64)
}
