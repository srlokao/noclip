#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use noclip_core::cancelamento::Cancelamento;
use noclip_win::{atualizar::*, internet::Destino};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::*, System::Threading::*};

struct Temp(PathBuf);
impl Temp {
    fn nova(nome: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "NoclipTeste-atualizar-{}-{nome}",
            std::process::id()
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn falso() -> PathBuf {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        assert!(
            Command::new(env!("CARGO"))
                .args(["build", "--locked", "--example", "atualizar_falso"])
                .status()
                .unwrap()
                .success()
        );
        std::env::current_exe()
            .unwrap()
            .ancestors()
            .map(|p| p.join("examples/atualizar_falso.exe"))
            .find(|p| p.is_file())
            .unwrap()
    })
    .clone()
}
fn processo(p: &Path) -> HANDLE {
    let pid = fs::read_to_string(p.with_extension("pid"))
        .unwrap()
        .parse()
        .unwrap();
    // SAFETY: somente espera no processo filho identificado pelo exemplo.
    unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid).unwrap() }
}
#[test]
fn troca_e_reabertura() {
    let tmp = Temp::nova("troca");
    let p = &tmp.0;
    let exe = p.join("Noclip.exe");
    let novo = p.join("Noclip.novo.exe");
    fs::copy(falso(), &novo).unwrap();
    assert!(trocar(p).is_err());
    fs::rename(&novo, &exe).unwrap();
    assert!(trocar(p).is_err());
    assert!(exe.exists());
    let filho = reabrir(&exe, false).unwrap();
    assert!(filho.esperar_abrir(Duration::from_secs(4)));
    let h = processo(&exe);
    // SAFETY: handle aberto acima.
    assert_eq!(unsafe { WaitForSingleObject(h, 150) }, WAIT_TIMEOUT);
    let original = fs::read(&exe).unwrap();
    let mut atualizado = original.clone();
    atualizado.push(0);
    fs::write(&novo, &atualizado).unwrap();
    trocar(p).unwrap();
    assert_eq!(fs::read(&exe).unwrap(), atualizado);
    // Como na vida real: quem volta atrás é a versão anterior, ainda em execução.
    desfazer(p).unwrap();
    assert_eq!(fs::read(&exe).unwrap(), original);
    assert!(!novo.exists());
    // Sem anterior para voltar, o Noclip que existe fica.
    assert!(desfazer(p).is_err());
    assert_eq!(fs::read(&exe).unwrap(), original);
    fs::write(exe.with_extension("fim"), "").unwrap();
    // SAFETY: espera pelo nosso filho antes de fechar.
    unsafe {
        assert_eq!(WaitForSingleObject(h, 4000), WAIT_OBJECT_0);
        CloseHandle(h).unwrap();
    }
    fs::remove_file(exe.with_extension("fim")).unwrap();
    for modo in ["sair", "travar"] {
        fs::write(exe.with_extension("modo"), modo).unwrap();
        let filho = reabrir(&exe, false).unwrap();
        if modo == "travar" {
            thread::sleep(Duration::from_millis(500));
            let h = processo(&exe);
            assert!(!filho.esperar_abrir(Duration::from_millis(200)));
            // SAFETY: handle válido até o fechamento.
            unsafe {
                assert_eq!(WaitForSingleObject(h, 0), WAIT_OBJECT_0);
                CloseHandle(h).unwrap();
            }
        } else {
            assert!(!filho.esperar_abrir(Duration::from_secs(3)))
        }
    }
}

fn preparar(p: &Path) -> [u8; 64] {
    let script = r#"
$ErrorActionPreference='Stop'
$chave="$pwd\privada"
$xy=& $env:PUBLICAR -Chave $chave -CriarChave
Add-Type -TypeDefinition '[assembly:System.Reflection.AssemblyInformationalVersion("2.3.4")] public class Falso {public static int Main(){return 0;}}' -OutputAssembly "$pwd\teste.exe" -OutputType ConsoleApplication
& $env:PUBLICAR -Chave $chave -Exe "$pwd\teste.exe" -Saida "$pwd"
$b=[Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($chave),$null,[Security.Cryptography.DataProtectionScope]::CurrentUser)
$k=[Security.Cryptography.CngKey]::Import($b,[Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob)
$a=[Security.Cryptography.ECDsaCng]::new($k)
$m=Get-Content atualizacao.json -Raw|ConvertFrom-Json
$m.tamanho=(Get-Item $env:FALSO).Length
$m.sha256=(Get-FileHash $env:FALSO).Hash.ToLowerInvariant()
function Assinar($nome,$texto){
$d=[Text.Encoding]::UTF8.GetBytes($texto)
[IO.File]::WriteAllBytes("$pwd\$nome",$d)
[IO.File]::WriteAllText("$pwd\$nome.sig",[Convert]::ToBase64String($a.SignData($d)))
}
Assinar ok ($m|ConvertTo-Json -Compress)
Assinar ruim '{'
$m.arquivo='..\x.exe'
Assinar nome ($m|ConvertTo-Json -Compress)
$xy
"#;
    let out = Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW.0)
        .current_dir(p)
        .env(
            "PUBLICAR",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ferramentas/publicar.ps1"),
        )
        .env("FALSO", falso())
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let hex = String::from_utf8(out.stdout).unwrap();
    let hex = hex.trim();
    assert_eq!(hex.len(), 128);
    std::array::from_fn(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
}
#[test]
fn publicacao_e_download() {
    use ErroAtualizacao::*;
    let tmp = Temp::nova("rede");
    let p = &tmp.0;
    let xy = preparar(p);
    let novo = p.join("Noclip.novo.exe");
    for (caso, esperado, pedir) in [
        ("atualizacao.json", None, true),
        ("ok", None, true),
        ("cache", None, false),
        ("igual", None, false),
        ("antiga", None, false),
        ("sig", Some(Assinatura), false),
        ("byte", Some(Assinatura), false),
        ("ruim", Some(Manifesto), false),
        ("nome", Some(Manifesto), false),
        ("corte", Some(Arquivo), true),
        ("maior", Some(Arquivo), true),
        ("sha", Some(Arquivo), true),
        ("404", Some(Rede), true),
        ("cancelar", Some(Cancelado), true),
        ("erro", Some(NaoAbre), true),
        ("travar", Some(NaoAbre), true),
    ] {
        let nome = match caso {
            "atualizacao.json" | "ruim" | "nome" => caso,
            _ => "ok",
        };
        let mut json = fs::read(p.join(nome)).unwrap();
        let mut sig = fs::read(p.join(format!("{nome}.sig"))).unwrap();
        let mut exe = fs::read(if caso == "atualizacao.json" {
            p.join("Noclip-2.3.4.exe")
        } else {
            falso()
        })
        .unwrap();
        match caso {
            "sig" => sig[0] = if sig[0] == 65 { 66 } else { 65 },
            "byte" => json[0] ^= 1,
            "corte" => {
                exe.pop();
            }
            "maior" => exe.push(0),
            "sha" => exe[0] ^= 1,
            _ => (),
        }
        fs::write(novo.with_extension("modo"), caso).unwrap();
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let origem = Origem {
            destino: Destino {
                host: "127.0.0.1".into(),
                porta: tcp.local_addr().unwrap().port(),
                seguro: false,
            },
            caminho: "/atualizacao.json".into(),
        };
        let c = Cancelamento::novo();
        let cancelar = c.clone();
        let servidor = thread::spawn(move || {
            let mut hora = None;
            for (i, b) in [json, sig, exe].into_iter().enumerate() {
                if i == 2 && !pedir {
                    break;
                }
                let (mut s, _) = tcp.accept().unwrap();
                let mut leitor = BufReader::new(&s);
                let mut linha = String::new();
                leitor.read_line(&mut linha).unwrap();
                assert!(linha.starts_with(&format!(
                    "GET /{} ",
                    [
                        "atualizacao.json",
                        "atualizacao.json.sig",
                        "Noclip-2.3.4.exe"
                    ][i]
                )));
                loop {
                    linha.clear();
                    if leitor.read_line(&mut linha).unwrap() == 0 || linha == "\r\n" {
                        break;
                    }
                }
                let status = if i == 2 && caso == "404" {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                write!(
                    s,
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                    b.len()
                )
                .unwrap();
                if i == 2 && caso == "cancelar" {
                    s.write_all(&b[..65536]).unwrap();
                    thread::sleep(Duration::from_millis(100));
                    hora = Some(Instant::now());
                    cancelar.cancelar();
                    let mut fim = String::new();
                    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                    let _ = BufReader::new(s).read_line(&mut fim);
                } else {
                    let _ = s.write_all(&b);
                }
            }
            hora
        });
        let atual = match caso {
            "igual" => "2.3.4",
            "antiga" => "2.4.0",
            _ => "1.0.0",
        };
        let r = procurar(&origem, &xy, atual, p, &c);
        let fim = Instant::now();
        assert_eq!(r.as_ref().err().copied(), esperado, "{caso}");
        if let Some(t) = servidor.join().unwrap() {
            assert!(fim.duration_since(t) < Duration::from_secs(1))
        }
        if esperado.is_some() {
            assert!(!novo.exists(), "{caso}");
        } else if matches!(caso, "igual" | "antiga") {
            assert!(r.unwrap().is_none())
        } else {
            assert_eq!(r.unwrap().unwrap().versao, "2.3.4");
            if caso != "ok" {
                fs::remove_file(&novo).unwrap();
            }
        }
    }
}
