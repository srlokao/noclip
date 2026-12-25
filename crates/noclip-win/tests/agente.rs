#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Agentes de programação com programas de mentira. Não abre o Claude Code nem o Codex.
use noclip_core::{
    agente::{Agente, Agentes, AvisoAgente, Pasta, PedidoAgente},
    contrato::Event,
};
use noclip_win::agente::{Central, OpcoesAgentes};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

fn exe() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let out = Command::new("cargo")
            .args(["build", "-p", "noclip-win", "--example", "agente_falso"])
            .args(["--locked", "--message-format=json"])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|v| v["target"]["name"] == "agente_falso" && v["executable"].is_string())
            .unwrap()["executable"]
            .as_str()
            .unwrap()
            .into()
    })
}

struct Banco {
    raiz: PathBuf,
    central: Central,
    avisos: Receiver<Event>,
}

impl Drop for Banco {
    fn drop(&mut self) {
        self.central.encerrar(Duration::from_secs(5));
        let _ = fs::remove_dir_all(&self.raiz);
    }
}

fn central(raiz: &Path, achar_exe: fn(Agente) -> Option<PathBuf>) -> (Central, Receiver<Event>) {
    let (tx, avisos) = channel();
    let opcoes = OpcoesAgentes {
        pasta_dados: raiz.join("dados"),
        preferido: Some(Agente::Codex),
        achar_exe,
        raizes: vec![raiz.join("casa")],
        fechadas: vec![raiz.join("casa/sistema")],
        largas: vec![raiz.join("casa/mesa")],
    };
    (
        Central::nova(opcoes, Box::new(move |e| drop(tx.send(e)))),
        avisos,
    )
}

impl Banco {
    fn novo() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let raiz = std::env::temp_dir().join(format!(
            "noclip-agente-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(raiz.join("casa/mesa")).unwrap();
        // O temporário do Windows pode vir com nome curto.
        let raiz = fs::canonicalize(&raiz).unwrap();
        let raiz = PathBuf::from(raiz.to_string_lossy().trim_start_matches(r"\\?\"));
        let (central, avisos) = central(&raiz, |_| Some(exe().into()));
        Self {
            raiz,
            central,
            avisos,
        }
    }

    fn pasta(&self, nome: &str) -> PathBuf {
        let p = self.raiz.join("casa").join(nome.replace('/', "\\"));
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn mandar(&mut self, quem: Agente, caso: &str, publicar: bool, continuar: bool) {
        let pasta = self.pasta(caso);
        self.central
            .iniciar(PedidoAgente {
                quem,
                pasta,
                texto: PEDIDO.into(),
                publicar,
                continuar,
            })
            .unwrap();
    }

    /// Os passos na ordem e o aviso final.
    fn ate_o_fim(&self) -> (Vec<String>, AvisoAgente) {
        let mut passos = vec![];
        loop {
            match self.avisos.recv_timeout(Duration::from_secs(20)).unwrap() {
                Event::Agente(AvisoAgente::Andando { texto, .. }) => passos.push(texto),
                Event::Agente(fim) => return (passos, fim),
                outro => panic!("{outro:?}"),
            }
        }
    }
}

const PEDIDO: &str = "é um \"teste\"\ncom duas linhas";

fn terminou(ok: bool, texto: &str) -> AvisoAgente {
    AvisoAgente::Terminou {
        ok,
        texto: texto.into(),
    }
}

#[test]
fn claude_trabalha_com_as_regras_e_continua_a_conversa() {
    let mut b = Banco::novo();
    b.mandar(Agente::Claude, "loja", false, true);
    let (passos, fim) = b.ate_o_fim();
    assert_eq!(passos, ["Começando", "Editando login.ts"]);
    let n = PEDIDO.len();
    // Dentro da pasta pode; fora e publicar, não.
    assert_eq!(
        fim,
        terminou(
            true,
            &format!("Claude, em loja: \"allow\" \"deny\" \"deny\" \"error\" false {n}")
        )
    );
    assert!(!b.central.trabalhando());
    assert!(b.central.resumo().contains("Último trabalho: Claude em "));

    b.mandar(Agente::Claude, "loja", true, true);
    assert_eq!(
        b.ate_o_fim().1,
        terminou(
            true,
            &format!("Claude, em loja: \"allow\" \"deny\" \"allow\" \"error\" true {n}")
        )
    );
}

#[test]
fn codex_trabalha_e_so_tem_rede_para_publicar() {
    let mut b = Banco::novo();
    b.mandar(Agente::Codex, "site", false, false);
    let (passos, fim) = b.ate_o_fim();
    assert_eq!(passos, ["Começando", "Rodando npm test", "Editando b.ts"]);
    assert_eq!(
        fim,
        terminou(true, "Codex, em site: rede false retomou false")
    );
    b.mandar(Agente::Codex, "site", true, true);
    assert_eq!(
        b.ate_o_fim().1,
        terminou(true, "Codex, em site: rede true retomou true")
    );
}

#[test]
fn erros_viram_frases_para_a_pessoa() {
    let mut b = Banco::novo();
    for (caso, frase) in [
        (
            "cota",
            "A cota do Claude acabou. Dá para trocar de IA no menu.",
        ),
        ("login", "Entre na sua conta do Claude e peça de novo."),
        ("cai", "O Claude fechou antes de terminar."),
    ] {
        b.mandar(Agente::Claude, caso, false, false);
        assert_eq!(
            b.ate_o_fim().1,
            terminou(false, &format!("Claude, em {caso}: {frase}"))
        );
    }
}

#[test]
fn conversa_que_sumiu_vira_uma_nova() {
    let mut b = Banco::novo();
    let pasta = b.pasta("loja").to_string_lossy().replace('\\', "\\\\");
    fs::create_dir_all(b.raiz.join("dados")).unwrap();
    fs::write(
        b.raiz.join("dados/agentes.json"),
        format!(r#"{{"conversas":[{{"agente":"claude","pasta":"{pasta}","id":"sumida"}}]}}"#),
    )
    .unwrap();
    // Outra abertura do programa lê o arquivo.
    (b.central, b.avisos) = central(&b.raiz, |_| Some(exe().into()));
    b.mandar(Agente::Claude, "loja", false, true);
    let fim = b.ate_o_fim().1;
    assert!(
        matches!(fim, AvisoAgente::Terminou { ok: true, .. }),
        "{fim:?}"
    );
}

#[test]
fn um_por_vez_e_parar_fecha_o_programa() {
    let mut b = Banco::novo();
    assert!(!b.central.parar());
    b.mandar(Agente::Claude, "eterno", false, false);
    let pedido = |pasta| PedidoAgente {
        quem: Agente::Codex,
        pasta,
        texto: "x".into(),
        publicar: false,
        continuar: false,
    };
    let outra = b.pasta("outra");
    assert_eq!(
        b.central.iniciar(pedido(outra.clone())),
        Err("Já tem um agente trabalhando.".into())
    );
    while !b.central.resumo().contains("Editando") {
        std::thread::sleep(Duration::from_millis(5));
    }
    let t = Instant::now();
    assert!(b.central.parar());
    assert_eq!(b.ate_o_fim().1, AvisoAgente::Parou);
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert!(!b.central.trabalhando());
    // O programa largou a pasta: ela pode ser apagada.
    fs::remove_dir_all(b.pasta("eterno")).unwrap();

    b.mandar(Agente::Claude, "eterno", false, false);
    assert!(b.central.encerrar(Duration::from_secs(3)));
    assert!(b.central.iniciar(pedido(outra)).is_err());
}

#[test]
fn acha_a_pasta_pelo_nome_e_recusa_as_largas() {
    let mut b = Banco::novo();
    let loja = b.pasta("mesa/Minha-Loja");
    b.pasta("mesa/node_modules/coisa");
    b.pasta("mesa/.oculta/segredo");
    b.pasta("sistema/config");
    b.pasta("a/site");
    let site = b.pasta("b/site");
    let c = &mut b.central;
    for nome in [
        "minha loja",
        " \"Minha-Loja\" ",
        "mesa/minha_loja",
        &loja.to_string_lossy(),
        &loja.join("..").join("minha-loja").to_string_lossy(),
    ] {
        assert_eq!(c.achar_pasta(nome), Pasta::Achada(loja.clone()), "{nome}");
    }
    assert_eq!(c.achar_pasta("b\\site"), Pasta::Achada(site.clone()));
    assert!(matches!(c.achar_pasta("site"), Pasta::Varias(v) if v.len() == 2));
    for nome in [
        "coisa",
        "segredo",
        "config",
        "nada",
        "",
        "..",
        "C:\\nao\\ha",
    ] {
        assert_eq!(c.achar_pasta(nome), Pasta::Nenhuma, "{nome}");
    }
    let casa = b.raiz.join("casa");
    for p in [
        PathBuf::from("C:\\"),
        b.raiz.clone(),
        casa.clone(),
        casa.join("mesa"),
        casa.join("sistema"),
        casa.join("sistema/config"),
    ] {
        assert_eq!(
            b.central.achar_pasta(&p.to_string_lossy()),
            Pasta::Proibida,
            "{p:?}"
        );
    }
    // Liberada, passa na frente das outras com o mesmo nome.
    b.central.liberar(&site);
    assert_eq!(b.central.achar_pasta("site"), Pasta::Achada(site));
}

#[test]
fn pasta_liberada_vale_para_as_de_dentro_e_fica_gravada() {
    let mut b = Banco::novo();
    let (loja, dentro, loja2) = (b.pasta("loja"), b.pasta("loja/api"), b.pasta("loja2"));
    assert!(!b.central.liberada(&loja));
    b.central.liberar(&loja);
    let (mut outra, _avisos) = central(&b.raiz, |_| None);
    for c in [&mut b.central, &mut outra] {
        assert!(c.liberada(&loja) && c.liberada(&dentro));
        assert!(!c.liberada(&loja2) && !c.liberada(loja.parent().unwrap()));
    }
    assert!(outra.resumo().contains("Pastas liberadas: "));
    assert_eq!(b.central.padrao(), Some(Agente::Codex));
    assert_eq!(outra.padrao(), None);
    assert!(!outra.instalado(Agente::Claude));
}
