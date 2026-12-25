#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(not(test), forbid(unsafe_code))]

mod app;
mod corpo;

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

use noclip_ui::janela::{CLASSE_ENTRADA, Capsula};
use noclip_win::{
    atualizar::{self, Origem},
    entrada, inicio,
    instancia::{ResultadoInstancia, esperar_vez, garantir_instancia_unica, mensagem_mostrar},
    internet::Destino,
    mostrar_erro, sistema,
};

use app::{Procura, Saida};

/// Servidor, caminho de `atualizacao.json` e chave pública de quem publica (`publicar.ps1`).
/// Sem isso, o Noclip não procura nada na internet.
const ATUALIZACAO: Option<(&str, &str, [u8; 64])> = None;
/// Quanto o Noclip reaberto espera o anterior terminar de fechar.
const PRAZO_VEZ: Duration = Duration::from_secs(15);
/// Sem sinal da versão nova neste tempo, a anterior volta.
const PRAZO_VERSAO_NOVA: Duration = Duration::from_secs(20);
const PRAZO_APAGAR: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Acao {
    Abrir,
    Conferir,
    Versao,
    /// Aberto por outro Noclip que está saindo: espera a vez e avisa por este evento. Conecta logo
    /// se ele saiu porque a pessoa escolheu a IA.
    Esperar {
        evento: OsString,
        conectar: bool,
    },
    Invalido,
}

fn interpretar_args<I, S>(args: I) -> Acao
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut iter = args.into_iter();
    if iter.next().is_none() {
        return Acao::Invalido;
    }

    let Some(primeiro) = iter.next().map(Into::into) else {
        return Acao::Abrir;
    };
    let segundo = iter.next().map(Into::into);
    let terceiro: Option<OsString> = iter.next().map(Into::into);
    let sobra = iter.next().is_some();

    if primeiro == OsStr::new("--conferir") && segundo.is_none() {
        Acao::Conferir
    } else if primeiro == OsStr::new("--versao") && segundo.is_none() {
        Acao::Versao
    } else if primeiro == OsStr::new("--esperar") {
        let conectar = terceiro.is_some();
        match segundo {
            Some(evento)
                if !evento.is_empty()
                    && terceiro.is_none_or(|t| t == OsStr::new("--conectar"))
                    && !sobra =>
            {
                Acao::Esperar { evento, conectar }
            }
            _ => Acao::Invalido,
        }
    } else {
        Acao::Invalido
    }
}

fn pasta_de_dados() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    if base.is_empty() {
        return None;
    }
    Some(PathBuf::from(base).join("Noclip"))
}

/// O executável aberto e a pasta dele.
fn programa() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let pasta = exe.parent()?.to_owned();
    Some((exe, pasta))
}

fn procura_de_versao() -> Option<Procura> {
    let (host, caminho, chave) = ATUALIZACAO?;
    let (exe, pasta) = programa()?;
    // A troca só conhece `Noclip.exe`; uma cópia com outro nome fica como está.
    if !exe.file_name()?.eq_ignore_ascii_case("Noclip.exe") {
        return None;
    }
    let origem = Origem {
        destino: Destino::https(host),
        caminho: caminho.to_owned(),
    };
    Some(Box::new(move |c| {
        let versao = env!("CARGO_PKG_VERSION");
        matches!(
            atualizar::procurar(&origem, &chave, versao, &pasta, c),
            Ok(Some(_))
        )
    }))
}

/// Troca o arquivo e abre a versão nova. Se ela não der sinal, a anterior volta sozinha.
fn trocar_versao() -> bool {
    let Some((exe, pasta)) = programa() else {
        return false;
    };
    if atualizar::trocar(&pasta).is_ok() {
        if atualizar::reabrir(&exe, false).is_ok_and(|novo| novo.esperar_abrir(PRAZO_VERSAO_NOVA)) {
            return true;
        }
        if atualizar::desfazer(&pasta).is_err() {
            return false;
        }
    }
    atualizar::reabrir(&exe, false).is_ok()
}

/// Um programa da IA pode levar um instante para soltar os arquivos dele.
fn apagar_dados(pasta: &Path, prazo: Duration) -> bool {
    let limite = Instant::now() + prazo;
    loop {
        match std::fs::remove_dir_all(pasta) {
            Ok(()) => return true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) if Instant::now() < limite => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return false,
        }
    }
}

fn abrir_capsula(evento: Option<OsString>, conectar: bool) -> ExitCode {
    let instancia = if evento.is_some() {
        let Ok(Some(guard)) = esperar_vez(PRAZO_VEZ) else {
            return ExitCode::from(1);
        };
        guard
    } else {
        match garantir_instancia_unica(CLASSE_ENTRADA) {
            Ok(ResultadoInstancia::Primeira(guard)) => guard,
            Ok(ResultadoInstancia::JaAberta) => return ExitCode::SUCCESS,
            Err(_) => {
                mostrar_erro("Noclip", "Não foi possível abrir o Noclip.");
                return ExitCode::from(1);
            }
        }
    };

    let Ok(msg_mostrar) = mensagem_mostrar() else {
        mostrar_erro("Noclip", "Não foi possível preparar a janela do Noclip.");
        return ExitCode::from(1);
    };

    let dados = pasta_de_dados();
    let ao_abrir = || {
        if let Some(evento) = &evento {
            atualizar::avisar_aberto(evento);
            let _ = atualizar::gravar_versao(env!("CARGO_PKG_VERSION"));
        }
    };
    let (saida, limpo) = match app::executar(
        dados.clone(),
        msg_mostrar,
        conectar,
        procura_de_versao(),
        ao_abrir,
    ) {
        Ok(fim) => fim,
        Err(msg) => {
            mostrar_erro("Noclip", msg);
            return ExitCode::from(1);
        }
    };
    // O próximo Noclip só abre depois disto.
    drop(instancia);

    let erro = match saida {
        Saida::Fim => None,
        Saida::Reabrir => (!programa()
            .is_some_and(|(exe, _)| atualizar::reabrir(&exe, true).is_ok()))
        .then_some("Não consegui abrir de novo. Abra o Noclip pelo atalho."),
        Saida::Atualizar => {
            (!trocar_versao()).then_some("Não consegui trocar de versão. Instale o Noclip de novo.")
        }
        Saida::Apagar => {
            let sem_inicio = inicio::definir(false).is_ok();
            let sem_dados = dados.is_some_and(|p| apagar_dados(&p, PRAZO_APAGAR));
            (!(sem_inicio && sem_dados))
                .then_some("Parte dos seus dados não pôde ser apagada. Feche a IA e tente de novo.")
        }
    };
    if let Some(erro) = erro {
        mostrar_erro("Noclip", erro);
    }
    let codigo = u8::from(erro.is_some());
    if !limpo {
        sistema::encerrar_na_marra(codigo.into());
    }
    ExitCode::from(codigo)
}

fn conferir() -> ExitCode {
    match Capsula::criar(0, 0) {
        Ok(capsula) => {
            drop(capsula);
            ExitCode::SUCCESS
        }
        Err(_) => ExitCode::from(1),
    }
}

/// Uma queda no meio de um clique ou atalho não pode deixar botão ou tecla presos no PC da pessoa.
/// O programa cai logo depois (`panic = "abort"`).
///
/// Para o diagnóstico fica só quando foi, em que versão e em que linha do código: a mensagem do
/// erro pode ter texto da pessoa. Sem a pasta de dados, nada é escrito.
fn ao_cair(soltar: fn(), dados: Option<PathBuf>) {
    std::panic::set_hook(Box::new(move |queda| {
        soltar();
        let Some(dados) = &dados else {
            return;
        };
        let onde = queda
            .location()
            .and_then(|l| Some((Path::new(l.file()).file_name()?.to_str()?, l.line())))
            .map(|(arquivo, linha)| format!(", {arquivo}:{linha}"))
            .unwrap_or_default();
        let texto = format!(
            "{}, versão {}{onde}",
            sistema::data_e_hora(),
            env!("CARGO_PKG_VERSION")
        );
        let _ = std::fs::write(dados.join(app::ARQUIVO_QUEDA), texto);
    }));
}

fn main() -> ExitCode {
    ao_cair(entrada::soltar_presas, pasta_de_dados());
    match interpretar_args(std::env::args_os()) {
        Acao::Abrir => abrir_capsula(None, false),
        Acao::Esperar { evento, conectar } => abrir_capsula(Some(evento), conectar),
        Acao::Conferir => conferir(),
        Acao::Versao => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Acao::Invalido => ExitCode::from(2),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use std::time::Duration;

    use super::{Acao, apagar_dados, interpretar_args};

    #[test]
    fn aceita_esperar_com_um_evento() {
        for (args, conectar) in [
            (&["Noclip.exe", "--esperar", "Local\\X"][..], false),
            (&["Noclip.exe", "--esperar", "Local\\X", "--conectar"], true),
        ] {
            assert_eq!(
                interpretar_args(args.iter().copied()),
                Acao::Esperar {
                    evento: "Local\\X".into(),
                    conectar
                }
            );
        }
        for args in [
            &["Noclip.exe", "--esperar"][..],
            &["Noclip.exe", "--esperar", ""],
            &["Noclip.exe", "--esperar", "", "--conectar"],
            &["Noclip.exe", "--esperar", "a", "b"],
            &["Noclip.exe", "--esperar", "a", "--conectar", "b"],
        ] {
            assert_eq!(interpretar_args(args.iter().copied()), Acao::Invalido);
        }
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn apaga_a_pasta_inteira_e_conta_quando_sobra_algo() {
        let pasta = std::env::temp_dir().join(format!("noclip_apagar_{}", std::process::id()));
        std::fs::create_dir_all(pasta.join("ia")).unwrap();
        let preso = std::fs::File::create(pasta.join("ia/preso.txt")).unwrap();
        // Aberto sem permissão para apagar, como um programa em execução.
        drop(preso);
        let preso = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(pasta.join("ia/preso.txt"))
                .unwrap()
        };
        assert!(!apagar_dados(&pasta, Duration::from_millis(150)));
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(preso);
        });
        assert!(apagar_dados(&pasta, Duration::from_secs(5)));
        assert!(!pasta.exists());
        assert!(apagar_dados(&pasta, Duration::ZERO));
    }

    #[test]
    fn abre_sem_argumentos() {
        assert_eq!(interpretar_args(["Noclip.exe"]), Acao::Abrir);
    }

    #[test]
    fn aceita_conferir() {
        assert_eq!(
            interpretar_args(["Noclip.exe", "--conferir"]),
            Acao::Conferir
        );
    }

    #[test]
    fn aceita_versao() {
        assert_eq!(interpretar_args(["Noclip.exe", "--versao"]), Acao::Versao);
    }

    #[test]
    fn recusa_argumento_desconhecido() {
        assert_eq!(interpretar_args(["Noclip.exe", "--ajuda"]), Acao::Invalido);
    }

    #[test]
    fn recusa_argumentos_extras() {
        assert_eq!(
            interpretar_args(["Noclip.exe", "--conferir", "--versao"]),
            Acao::Invalido
        );
    }

    #[test]
    fn recusa_lista_vazia() {
        let vazio: [&str; 0] = [];
        assert_eq!(interpretar_args(vazio), Acao::Invalido);
    }

    #[test]
    fn recusa_utf16_invalido_sem_panico() {
        // Surrogate isolado (UTF-16 inválido para UTF-8)
        let invalido = OsString::from_wide(&[0xD800]);
        assert_eq!(
            interpretar_args([OsString::from("Noclip.exe"), invalido]),
            Acao::Invalido
        );
    }
}
