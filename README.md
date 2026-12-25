<p align="center">
  <img src="docs/imagens/banner.png" alt="Noclip: você pede, ele mexe no PC por você" width="100%">
</p>

<p align="center">
  <a href="https://github.com/srlokao/noclip/releases/latest"><img src="https://img.shields.io/github/v/release/srlokao/noclip?label=baixar&color=FF1FD8&labelColor=0b0b0e" alt="Baixar a última versão"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0b0b0e" alt="Windows 10 e 11">
  <img src="https://img.shields.io/badge/feito%20em-Rust-0b0b0e" alt="Feito em Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licen%C3%A7a-MIT-0b0b0e" alt="Licença MIT"></a>
</p>

<p align="center"><b>Português</b> · <a href="README.en.md">English</a></p>

O **Noclip** é uma alternativa open source ao Skydive, da OpenAI: uma ilha no topo da tela. Você
escreve o que quer, uma IA olha a tela e usa o mouse e o teclado para fazer: abre programas, procura
coisas, preenche campos, troca de aba.

<p align="center">
  <img src="docs/imagens/ilha.gif" alt="A ilha recebendo um pedido, trabalhando e avisando que terminou" width="720">
</p>

> [!IMPORTANT]
> Por enquanto só tem para **Windows**. As versões para **macOS e Linux** já estão sendo desenvolvidas.

## O que ele faz

- **Usa a IA que você já tem:** Claude, Codex ou Gemini, pela sua própria conta.
- **Não pergunta à toa.** O simples ele faz direto. Antes de comprar, apagar ou enviar algo que ele
  mesmo escreveu, pergunta. Senha é sempre você quem digita.
- **Para quando você quiser.** `Esc` para na hora. Mexeu no mouse, ele espera e volta depois.
- **Passa trabalho de código** ao Claude Code ou ao Codex, e mostra o andamento numa ilha ao lado.
- **É leve.** Um `.exe` de 3 MB, sem navegador embutido.

<p align="center">
  <img src="docs/imagens/telas.png" alt="Todas as telas: parado, escrevendo, trabalhando, pronto, erro, confirmação, menu e escolha da IA" width="100%">
</p>

## Começar

1. Baixe o `Noclip.exe` (abre direto) ou o `Noclip-Setup.exe` (instala) na
   [página de versões](https://github.com/srlokao/noclip/releases/latest).
2. Abra. Se ele não achar nenhuma IA no PC, pergunta qual você usa e mostra onde instalar e entrar.
3. Aperte `Ctrl` `Alt` `M`, escreva o pedido e dê `Enter`.

> [!NOTE]
> O programa ainda não tem assinatura digital, então o Windows pode avisar que não conhece o
> aplicativo. Para abrir mesmo assim: **Mais informações** e depois **Executar assim mesmo**.

| Para | Faça |
| --- | --- |
| Pedir | `Ctrl` `Alt` `M` ou clique na ilha |
| Corrigir no meio | Clique na ilha e escreva o que mudou |
| Parar | `Esc` |
| Falar em vez de escrever | Microfone na ilha, só com o Gemini |
| Abrir o menu | Botão direito na ilha |

No menu, **Fazer** deixa ele agir, **Mostrar** só aponta onde clicar, e **Manual** pergunta antes de
cada ação.

## Privacidade

- Para trabalhar, o Noclip manda **a imagem da tela e o seu pedido** para a IA que você escolheu.
- Ajustes ficam só no seu PC, em `%LocalAppData%\Noclip`. O menu tem "Apagar meus dados".
- Gravações de voz não vão para o disco.
- A ilha não aparece em prints nem em chamadas, a não ser que você ligue isso no menu.

É uma IA mexendo no seu computador, e ela pode errar. Fique de olho no que for importante.

## Stack

| Parte | Tecnologia |
| --- | --- |
| Linguagem | [Rust](https://www.rust-lang.org), edição 2024 |
| Acesso ao Windows | [`windows`](https://crates.io/crates/windows), direto nas APIs do sistema |
| Desenho e animação | Windows.UI.Composition, Direct2D e DirectWrite |
| Ler a tela | Captura por GDI e DXGI, controles e abas por UI Automation |
| Conversa com as IAs | Os programas oficiais: Claude Code, Codex e o cliente do Gemini |
| Internet e chaves | WinHTTP e DPAPI |
| Regras e dados | `serde`, `serde_json`, `regex` e `fancy-regex` |
| Instalador | [Inno Setup](https://jrsoftware.org/isinfo.php) |

Sem Electron, sem navegador embutido e com só seis bibliotecas diretas.

### Como um pedido anda

```mermaid
flowchart LR
    A[Você pede na ilha] --> B{É simples?}
    B -- sim --> E
    B -- não --> C[A IA olha a tela]
    C --> D[Regras de segurança]
    D -- sério --> P[Pergunta a você]
    P --> E[Mouse e teclado]
    D -- tranquilo --> E
    E --> F{Terminou?}
    F -- não --> C
    F -- sim --> G[Avisa na ilha]
```

## Compilar

Precisa do [Rust](https://rustup.rs) e das ferramentas de C++ do Visual Studio. A versão certa do
Rust é baixada sozinha.

```powershell
cargo build --release --locked      # target\release\Noclip.exe
.\ferramentas\verificar.ps1         # formatação, clippy, testes e tamanho
```

Os testes abrem janelas por alguns segundos.

| Pasta | O que tem |
| --- | --- |
| `crates/noclip` | O programa: junta tudo |
| `crates/noclip-core` | Regras, decisões e conversa com a IA, sem depender do Windows |
| `crates/noclip-win` | Tela, mouse, teclado, voz e os programas das IAs |
| `crates/noclip-ui` | A ilha: desenho, animação e leitor de tela |
| `provas` | Casos gravados da versão antiga em Python, que o Rust precisa repetir |
| `docs` | [Manual](docs/manual.html) e [decisões do projeto](docs/DECISOES.md) |

## Contribuir

Achou um erro ou teve uma ideia? Abra uma [issue](https://github.com/srlokao/noclip/issues/new/choose).
Para mandar código, leia o [CONTRIBUTING.md](CONTRIBUTING.md). Falha de segurança tem caminho próprio:
[SECURITY.md](SECURITY.md).

## Licença

[MIT](LICENSE): pode usar, mudar e distribuir, inclusive em projeto comercial, mantendo o aviso de
autoria. Este projeto é independente e não tem ligação com a OpenAI, a Anthropic nem o Google.
