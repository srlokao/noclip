<p align="center">
  <img src="docs/imagens/banner.png" alt="Noclip: you ask, it uses your PC for you" width="100%">
</p>

<p align="center">
  <a href="https://github.com/srlokao/noclip/releases/latest"><img src="https://img.shields.io/github/v/release/srlokao/noclip?label=download&color=FF1FD8&labelColor=0b0b0e" alt="Download the latest version"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0b0b0e" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/made%20with-Rust-0b0b0e" alt="Made with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-0b0b0e" alt="MIT license"></a>
</p>

<p align="center"><a href="README.md">Português</a> · <b>English</b></p>

**Noclip** is an open source alternative to OpenAI's Skydive: an island at the top of your screen.
You type what you want, and an AI looks at the screen and uses the mouse and keyboard to do it: it
opens programs, looks things up, fills in fields and switches tabs.

<p align="center">
  <img src="docs/imagens/ilha.gif" alt="The island taking a request, working and saying it is done" width="720">
</p>

> [!IMPORTANT]
> **Windows** only for now. The **macOS and Linux** versions are already in development.
> The app itself is currently in Brazilian Portuguese only.

## What it does

- **Uses the AI you already have:** Claude, Codex or Gemini, through your own account.
- **Doesn't ask for no reason.** Simple things are done right away. It asks before buying, deleting or
  sending something it wrote itself. You are always the one who types passwords.
- **Stops when you want.** `Esc` stops it at once. Move the mouse and it waits, then carries on.
- **Hands coding work** to Claude Code or Codex, and shows the progress in a second island.
- **Lightweight.** A 3 MB `.exe`, with no embedded browser.

## Getting started

1. Download `Noclip.exe` (runs directly) or `Noclip-Setup.exe` (installs) from the
   [releases page](https://github.com/srlokao/noclip/releases/latest).
2. Open it. If it finds no AI on your PC, it asks which one you use and shows where to install it and
   sign in.
3. Press `Ctrl` `Alt` `M`, type your request and hit `Enter`.

> [!NOTE]
> The program is not code-signed yet, so Windows may say it doesn't recognize the app. To open it
> anyway: **More info**, then **Run anyway**.

| To | Do this |
| --- | --- |
| Ask | `Ctrl` `Alt` `M` or click the island |
| Correct it midway | Click the island and type what changed |
| Stop | `Esc` |
| Speak instead of typing | Microphone on the island, Gemini only |
| Open the menu | Right-click the island |

## Privacy

- To work, Noclip sends **the screen image and your request** to the AI you chose.
- Settings stay on your PC, in `%LocalAppData%\Noclip`. The menu has an option to delete your data.
- Voice recordings are not written to disk.
- The island doesn't show up in screenshots or calls unless you turn that on in the menu.

This is an AI using your computer, and it can make mistakes. Keep an eye on anything important.

## Stack

| Part | Technology |
| --- | --- |
| Language | [Rust](https://www.rust-lang.org), 2024 edition |
| Windows access | [`windows`](https://crates.io/crates/windows), straight to the system APIs |
| Drawing and animation | Windows.UI.Composition, Direct2D and DirectWrite |
| Reading the screen | GDI and DXGI capture, controls and tabs through UI Automation |
| Talking to the AIs | The official programs: Claude Code, Codex and the Gemini client |
| Network and keys | WinHTTP and DPAPI |
| Installer | [Inno Setup](https://jrsoftware.org/isinfo.php) |

## Building

You need [Rust](https://rustup.rs) and the Visual Studio C++ tools.

```powershell
cargo build --release --locked      # target\release\Noclip.exe
.\ferramentas\verificar.ps1         # formatting, clippy, tests and size
```

The tests open windows for a few seconds.

## Contributing

Issues and pull requests are welcome in English or Portuguese. The code and its comments are in
Portuguese. The [contribution guide](CONTRIBUTING.md) and the [security policy](SECURITY.md) are in
Portuguese too.

## License

[MIT](LICENSE). This is an independent project, not affiliated with OpenAI, Anthropic or Google.
