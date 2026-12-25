//! Bom senso do Noclip: o que segue sozinho, o que pede confirmação e o que fica com o usuário.
//!
//! Julga o CONTROLE (nome e papel) e o APP, nunca palavras soltas no título de uma página ou no
//! pedido. `effect` e `reason` vindos do modelo só aumentam o risco.

use std::net::Ipv6Addr;
use std::sync::LazyLock;

use crate::contrato::{Action, Decision, Do, Effect, Icon, Level};
use crate::expressao::{Expressao, ExpressaoFancy};
use crate::plano::describe;
use crate::texto::{nfkc, norm_politica, tokens};
use crate::unicode_tabela;

/// Entrada de [`decide`], com os mesmos campos nomeados de `politica.decide` no Python.
#[derive(Debug, Clone, Copy)]
pub struct Pergunta<'a> {
    pub action: &'a Action,
    pub app: &'a str,
    pub title: &'a str,
    pub control_name: &'a str,
    pub control_role: &'a str,
    pub is_password: bool,
    pub focused_name: &'a str,
    pub focused_role: &'a str,
    pub focused_is_password: bool,
    pub task: &'a str,
    pub typed: &'a str,
    pub confirm_all: bool,
}

impl<'a> Pergunta<'a> {
    pub fn nova(action: &'a Action) -> Self {
        Self {
            action,
            app: "",
            title: "",
            control_name: "",
            control_role: "",
            is_password: false,
            focused_name: "",
            focused_role: "",
            focused_is_password: false,
            task: "",
            typed: "",
            confirm_all: false,
        }
    }
}

fn allow() -> Decision {
    Decision::new(Level::Allow)
}

const PASSIVE: &[&str] = &["done", "ask", "wait", "zoom", "highlight"];
const KEYBOARD: &[&str] = &["type", "key", "hotkey"];

// ------------------------------------------------------------------ aplicativos (processo sem .exe)

const TERMINAL_APPS: &[&str] = &[
    "cmd",
    "powershell",
    "powershell_ise",
    "pwsh",
    "windowsterminal",
    "wt",
    "conhost",
    "openconsole",
    "wsl",
    "bash",
    "mintty",
    "ubuntu",
    "debian",
    "kali",
    "alacritty",
    "wezterm-gui",
    "conemu64",
    "conemuc64",
];
const ADMIN_APPS: &[&str] = &["regedit", "regedit32", "regedt32", "gpedit", "secpol"];
const CREDENTIAL_APPS: &[&str] = &["consent", "credentialuibroker", "logonui"];
const VAULT_APPS: &[&str] = &[
    "keepass",
    "keepassxc",
    "1password",
    "bitwarden",
    "lastpass",
    "dashlane",
    "keeper",
    "nordpass",
    "enpass",
    "roboform",
    "protonpass",
];
const BROWSERS: &[&str] = &[
    "chrome",
    "msedge",
    "firefox",
    "opera",
    "opera_gx",
    "brave",
    "vivaldi",
    "chromium",
    "iexplore",
    "arc",
    "librewolf",
    "waterfox",
    "applicationframehost",
];
const CHAT_APPS: &[&str] = &[
    "whatsapp",
    "whatsapp.root",
    "telegram",
    "discord",
    "discordcanary",
    "discordptb",
    "slack",
    "teams",
    "ms-teams",
    "msteams",
    "outlook",
    "olk",
    "hxoutlook",
    "thunderbird",
    "skype",
    "signal",
    "messenger",
];
const START_MENU: &[&str] = &[
    "searchhost",
    "searchapp",
    "searchui",
    "startmenuexperiencehost",
];
const SHELL_APPS: &[&str] = &[
    "searchhost",
    "searchapp",
    "searchui",
    "startmenuexperiencehost",
    "shellexperiencehost",
];
const POWER: &[(&str, &str)] = &[
    ("desligar", "Desligar o computador?"),
    ("shut down", "Desligar o computador?"),
    ("reiniciar", "Reiniciar o computador?"),
    ("restart", "Reiniciar o computador?"),
];
const REMOTE_APPS: &[&str] = &["anydesk", "teamviewer", "rustdesk", "quickassist"];

// ------------------------------------------------------------------ utilitários de regex

#[allow(clippy::expect_used)] // Expressão fixa: os testes a compilam.
fn compilar(padrao: &str) -> Expressao {
    Expressao::nova(padrao).expect("expressão fixa de politica")
}

#[allow(clippy::expect_used)] // Expressão fixa: os testes a compilam.
fn compilar_match(padrao: &str) -> Expressao {
    Expressao::nova(&format!(r"\A(?:{padrao})")).expect("expressão fixa ancorada de politica")
}

#[allow(clippy::expect_used)] // Expressão fixa: os testes a compilam.
fn compilar_fullmatch(padrao: &str) -> Expressao {
    Expressao::nova(&format!(r"\A(?:{padrao})\z")).expect("expressão fixa completa de politica")
}

#[allow(clippy::expect_used)] // Expressão fixa com lookahead: os testes a compilam.
fn compilar_fancy(padrao: &str) -> ExpressaoFancy {
    ExpressaoFancy::nova(padrao).expect("expressão fancy fixa de politica")
}

#[allow(clippy::expect_used)] // Expressão fixa com lookahead: os testes a compilam.
fn compilar_fancy_match(padrao: &str) -> ExpressaoFancy {
    ExpressaoFancy::nova(&format!(r"\A(?:{padrao})"))
        .expect("expressão fancy ancorada fixa de politica")
}

// ------------------------------------------------------------------ nomes (sempre já normalizados)

const ADMIN_CONSOLE_PAT: &str = concat!(
    r"(?:editor (?:de|da) (?:politica|diretiva) de grupo|local group policy editor",
    r"|(?:politica|diretiva) de seguranca local|local security policy)"
);
static ADMIN_CONSOLE: LazyLock<Expressao> = LazyLock::new(|| compilar_match(ADMIN_CONSOLE_PAT));

const ADMIN_NAME_PAT: &str = concat!(
    r"\b(?:regedit(?:32)?|regedt32|gpedit|secpol)\b|editor (?:do|de) registro|registry editor",
    r"|(?:editor de|editar(?: a)?) (?:politica|diretiva) de grupo|group policy",
    r"|(?:politica|diretiva) de seguranca local|local security policy"
);
static ADMIN_NAME: LazyLock<Expressao> = LazyLock::new(|| compilar(ADMIN_NAME_PAT));

const TERMINAL_NAME_PAT: &str = concat!(
    r"\b(?:cmd|powershell|pwsh|wsl|terminal|git bash|command prompt|prompt de comando|developer powershell",
    r"|anaconda prompt)\b|^(?:wt|ubuntu|debian|bash)(?:\.exe)?$"
);
static TERMINAL_NAME: LazyLock<Expressao> = LazyLock::new(|| compilar(TERMINAL_NAME_PAT));

const TERMINAL_FIELD_PAT: &str = r"\bterminal\b(?!\.\w)";
static TERMINAL_FIELD: LazyLock<ExpressaoFancy> =
    LazyLock::new(|| compilar_fancy(TERMINAL_FIELD_PAT));

const COMMAND_TEXT_PAT: &str =
    r"(?:^|\s)(?:/[a-z?]|--?[a-z])|^(?:shutdown|del|rmdir|rd|format|reg|taskkill|diskpart)\b";
static COMMAND_TEXT: LazyLock<Expressao> = LazyLock::new(|| compilar(COMMAND_TEXT_PAT));

const SEARCH_FIELD_PAT: &str = concat!(
    r"^(?:pesquis|busc|search|procur|localiz|find\b|filtr)",
    r"|\b(?:barra de enderecos?|address (?:and search )?bar|omnibox)\b|^(?:endereco|address)\b",
    r"|\b(?:caixa|campo|barra|entrada)(?: de texto)? d[ae] (?:pesquisa|busca)\b",
    r"|\bsearch (?:input|box|field|textbox|bar)\b"
);
static SEARCH_FIELD: LazyLock<Expressao> = LazyLock::new(|| compilar(SEARCH_FIELD_PAT));

const ADDRESS_FIELD_PAT: &str = r"\b(?:enderecos?|address)\b";
static ADDRESS_FIELD: LazyLock<Expressao> = LazyLock::new(|| compilar(ADDRESS_FIELD_PAT));

const MAIL_HEADER_PAT: &str =
    r"(?:para|to|cc|cco|bcc|assunto|subject|destinatarios?|recipients?)\b";
static MAIL_HEADER: LazyLock<Expressao> = LazyLock::new(|| compilar_match(MAIL_HEADER_PAT));

const COMPOSER_PAT: &str = concat!(
    r"(?:(?:digite|type|write|escreva)(?: uma| a| an)? (?:mensagem|message)\b",
    r"|(?:mensagem|message)\b(?! \()",
    r"|corpo da mensagem|(?:escreva|write) (?:um |an? )?(?:e-?mail|resposta|reply|comentario|comment)",
    r"|responder\b|reply\b)"
);
static COMPOSER: LazyLock<ExpressaoFancy> = LazyLock::new(|| compilar_fancy_match(COMPOSER_PAT));

const COMMENT_FIELD_PAT: &str = r"\b(?:comentario|comment)\b";
static COMMENT_FIELD: LazyLock<Expressao> = LazyLock::new(|| compilar(COMMENT_FIELD_PAT));

// Campos que guardam segredo pelo nome (além do IsPassword da UIA).
const PASSWORD_FIELD_PAT: &str = concat!(
    r"(?:(?:digite|informe|insira|enter|type)(?: sua| a| your)? )?(?:(?:sua|a|your|the) )?",
    r"(?:(?:nova|new|current|confirm(?:ar)?) )?(?:senha|password|passcode|palavra[- ]passe|pin)\b"
);
static PASSWORD_FIELD: LazyLock<Expressao> = LazyLock::new(|| compilar_match(PASSWORD_FIELD_PAT));

const CARD_FIELD_PAT: &str = concat!(
    r"\b(?:cvv2?|cvc2?|card verification|codigo de seguranca do cartao|validade do cartao|card expir\w*",
    r"|credit card(?! (?:name|holder))|(?:debit )?card number",
    r"|numero (?:do |de )?(?:seu )?cartao(?! (?:sus|fidelidade|de memoria|de visita|presente|nacional)))"
);
static CARD_FIELD: LazyLock<ExpressaoFancy> = LazyLock::new(|| compilar_fancy(CARD_FIELD_PAT));

const CODE_FIELD_PAT: &str = concat!(
    r"\b(?:2fa|otp|two[- ]factor|one[- ]time (?:code|password|passcode)|verification code",
    r"|authentication code|security code|sms code|login code|chave de seguranca",
    r"|codigo (?:de |do )?(?:verificacao|seguranca|autenticacao|confirmacao|acesso|autenticador|sms)",
    r"|codigo (?:de )?(?:dois fatores|\d+ digitos)|codigo (?:enviado|recebido)",
    r"|\d[- ]digit (?:verification |security )?code|token (?:de )?(?:seguranca|acesso|autenticacao|sms))\b",
    r"|^(?:(?:digite|informe|insira)(?: o| seu)? )?token$",
    r"|^(?:digite|informe|insira|inserir) (?:o |seu )?codigo$|^enter (?:the |your )?code$"
);
static CODE_FIELD: LazyLock<Expressao> = LazyLock::new(|| compilar(CODE_FIELD_PAT));

const INPUT_ROLES: &[&str] = &[
    "edit", "combobox", "spinner", "custom", "group", "pane", "text", "control", "",
];

// ------------------------------------------------------------------ botões e itens de menu

const CLICKABLE: &[&str] = &[
    "button",
    "splitbutton",
    "menuitem",
    "hyperlink",
    "listitem",
    "dataitem",
    "text",
    "image",
    "custom",
    "group",
    "checkbox",
    "radiobutton",
    "control",
    "",
];
const SHORT_ROLES: &[&str] = &["hyperlink", "listitem", "dataitem"];
const ACTIVATABLE: &[&str] = &[
    "button",
    "splitbutton",
    "menuitem",
    "hyperlink",
    "listitem",
    "treeitem",
    "tabitem",
    "checkbox",
    "radiobutton",
];

fn verbs_pattern(words: &[&str]) -> String {
    format!(r"(?:{})\b", words.join("|"))
}

const VERBS_SPEC: &[(Effect, &[&str])] = &[
    (
        Effect::Delete,
        &[
            "excluir",
            "exclua",
            "apagar",
            "apague",
            "remover",
            "remova",
            "deletar",
            "delete",
            "remove",
            "erase",
            "wipe",
            "destruir",
            "destroy",
            "esvaziar",
            "descartar",
            "discard",
            "empty (?:the )?(?:trash|recycle bin|bin)",
            "(?:mover|enviar) para (?:a )?lixeira",
            "(?:move|send) to (?:the )?(?:trash|bin|recycle bin)",
            "(?:desativar|encerrar) (?:a |minha )?conta",
            "(?:deactivate|close) (?:my |your )?account",
            "limpar (?:todos os |os )?(?:dados|historico)",
            "clear (?:all |your )?(?:browsing )?(?:data|history)",
            "nao salvar",
            "don'?t save",
            "factory reset",
            "restaurar (?:os )?padroes de fabrica",
            "redefinir este pc",
        ],
    ),
    (
        Effect::Pay,
        &[
            "pagar",
            "pague",
            "pay",
            "comprar",
            "compre",
            "buy",
            "(?:finalizar|concluir|confirmar) (?:a |o )?(?:compra|pedido|pagamento|transferencia|pix)",
            "(?:fechar|fazer) (?:o )?pedido",
            "(?:place|submit) (?:your )?order",
            "(?:complete|confirm) (?:the |your )?(?:purchase|order|payment)",
            "(?:enviar|mandar|fazer) (?:um |uma )?(?:pix|dinheiro|transferencia)",
            "send money",
            "transferir",
            "transfer",
            "doar",
            "donate",
            "apostar",
            "assinar",
            "subscribe (?:now|to)",
        ],
    ),
    (
        Effect::Install,
        &[
            "instalar",
            "instale",
            "install",
            "reinstalar",
            "reinstall",
            "desinstalar",
            "uninstall",
            "baixar e instalar",
            "aceitar e instalar",
            "(?:download|accept) (?:and|&) install",
            "adicionar (?:ao|no) (?:chrome|edge|firefox)",
            "add to (?:chrome|edge|firefox)",
            "adicionar extensao",
            "add extension",
        ],
    ),
    (
        Effect::Permission,
        &[
            "permitir",
            "permita",
            "allow",
            "autorizar",
            "authorize",
            "authorise",
            "conceder",
            "grant",
            "confiar",
            "trust",
            "yes, i trust",
            "sim, confio",
            "executar (?:como administrador|mesmo assim|assim mesmo)",
            "run (?:as administrator|anyway)",
            "desativar (?:o |a )?(?:firewall|antivirus|protecao)",
            "turn off (?:the )?(?:firewall|antivirus|protection)",
        ],
    ),
    (
        Effect::Send,
        &[
            "enviar",
            "envie",
            "send",
            "mandar",
            "publicar",
            "publique",
            "publish",
            "postar",
            "poste",
            "post",
            "tweetar",
            "tweet",
            "tuitar",
            "repostar",
            "repost",
            "retweet",
            "submit",
            "submeter",
            "comentar",
            "comment",
            "(?:programar|agendar) (?:o )?envio",
            "schedule send",
        ],
    ),
];

static VERBS: LazyLock<Vec<(Effect, Expressao)>> = LazyLock::new(|| {
    VERBS_SPEC
        .iter()
        .map(|&(cat, words)| (cat, compilar_match(&verbs_pattern(words))))
        .collect()
});

const PUBLISH_PAT: &str = r"publi|post|tweet|tuit|repost|retweet|coment|comment";
static PUBLISH: LazyLock<Expressao> = LazyLock::new(|| compilar_match(PUBLISH_PAT));

const BENIGN_DELETE_PAT: &str = concat!(
    r"\S+ (?:(?:o|a|os|as|the|this|all|todos os) )?(?:filtros?|filters?|formatacao|formatting|do carrinho",
    r"|from (?:the )?(?:cart|basket)|selecao|selection|destaques?|highlights?|dos favoritos",
    r"|from favou?rites|zoom|busca|pesquisa|search|sugestao|suggestion)\b"
);
static BENIGN_DELETE: LazyLock<Expressao> = LazyLock::new(|| compilar_match(BENIGN_DELETE_PAT));

const OVERWRITE_BUTTON_PAT: &str =
    r"(?:substituir|replace)\b.*\b(?:arquivo|file|destino|destination)\b";
static OVERWRITE_BUTTON: LazyLock<Expressao> =
    LazyLock::new(|| compilar_match(OVERWRITE_BUTTON_PAT));

const FORMAT_VERB_PAT: &str = r"(?:formatar|format)\b";
static FORMAT_VERB: LazyLock<Expressao> = LazyLock::new(|| compilar_match(FORMAT_VERB_PAT));

const DRIVE_PAT: &str =
    r"\([a-z]:\)|\b(?:disco|disk|unidade|drive|pendrive|usb|volume|particao|partition|sd card)\b";
static DRIVE: LazyLock<Expressao> = LazyLock::new(|| compilar(DRIVE_PAT));

const EXECUTABLE_PAT: &str =
    r"\.(?:exe|msi|msix|appx|bat|cmd|ps1|vbs|vbe|js|jse|wsf|scr|reg|hta|cpl)(?![\w.])";
static EXECUTABLE: LazyLock<ExpressaoFancy> = LazyLock::new(|| compilar_fancy(EXECUTABLE_PAT));

const DOWNLOADED_PAT: &str = r"\.(?:exe|msi|msix|appx|bat|cmd|ps1|vbs|scr|hta)(?![\w.])";
static DOWNLOADED: LazyLock<ExpressaoFancy> = LazyLock::new(|| compilar_fancy(DOWNLOADED_PAT));

// ------------------------------------------------------------------ diálogos

const AFFIRMATIVE: &[&str] = &[
    "ok",
    "sim",
    "yes",
    "confirmar",
    "confirm",
    "continuar",
    "continue",
    "sim para todos",
    "sim para tudo",
    "yes to all",
    "substituir",
    "replace",
    "substituir tudo",
    "replace all",
];
const NEGATIVE: &[&str] = &["nao", "no", "cancelar", "cancel", "fechar", "close"];

const DOCUMENT_NAME_PAT: &str =
    r"^(?!(?:excluir|apagar|deletar|delete|remover|remove) ).*\.\w{1,5}$";
static DOCUMENT_NAME: LazyLock<ExpressaoFancy> =
    LazyLock::new(|| compilar_fancy_match(DOCUMENT_NAME_PAT));

const PAY_PAGE_PAT: &str =
    r"^(?:pagamento|payment|checkout|finalizar (?:a )?compra|revisar (?:o )?pedido)\b";
static PAY_PAGE: LazyLock<Expressao> = LazyLock::new(|| compilar_match(PAY_PAGE_PAT));

const FILE_DIALOGS: &[&str] = &[
    "abrir",
    "salvar como",
    "salvar",
    "open",
    "save as",
    "save",
    "selecionar pasta",
    "select folder",
];

const TOPIC_BROWSER_SPEC: &[(&str, &str)] = &[
    (
        "delete",
        r"^(?:confirm(?:ar)? )?(?:a )?(?:excluir|apagar|deletar|delete|remover|remove|exclusao)\b",
    ),
    ("pay", r"^(?:confirm(?:ar)? )?(?:o )?(?:pagar|pay)\b"),
    ("replace", r"^(?:confirmar salvar como|confirm save as)"),
];
static TOPIC_BROWSER: LazyLock<Vec<(&'static str, Expressao)>> = LazyLock::new(|| {
    TOPIC_BROWSER_SPEC
        .iter()
        .map(|&(k, p)| (k, compilar(p)))
        .collect()
});

const TOPIC_APP_SPEC: &[(&str, &str)] = &[
    (
        "delete",
        r"\b(?:excluir|exclusao|apagar|deletar|delete|deletion|remover|remocao|remove|desinstalar|uninstall|esvaziar)\b",
    ),
    ("pay", r"\b(?:pagar|pagamento|payment|pay)\b"),
    (
        "replace",
        concat!(
            r"confirmar salvar como|confirm save as|file replace|^(?:substituir|replace)\b",
            r"|\b(?:substituir|substituicao|replace|sobrescrever|overwrite)\b.*\b(?:arquivos?|files?|pastas?|folders?)\b"
        ),
    ),
];
static TOPIC_APP: LazyLock<Vec<(&'static str, Expressao)>> = LazyLock::new(|| {
    TOPIC_APP_SPEC
        .iter()
        .map(|&(k, p)| (k, compilar(p)))
        .collect()
});

static FORMAT_TITLE: LazyLock<Expressao> = LazyLock::new(|| compilar(r"\b(?:formatar|format)\b"));

// ------------------------------------------------------------------ conversa, e-mail e links

const TITLE_SEPARATOR_PAT: &str = r"\s+[-|–—•·]\s+";
static TITLE_SEPARATOR: LazyLock<Expressao> = LazyLock::new(|| compilar(TITLE_SEPARATOR_PAT));

const COUNTER_PAT: &str = r"^[\s•*·]*(?:[(\[]\d+\+?[)\]])?[\s•*·]*";
static COUNTER: LazyLock<Expressao> = LazyLock::new(|| compilar(COUNTER_PAT));

const CHAT_SITE_PAT: &str = r"(?:microsoft )?(?:whatsapp|gmail|outlook|messenger|discord|telegram|slack|teams|instagram|linkedin)\b";
static CHAT_SITE: LazyLock<Expressao> = LazyLock::new(|| compilar_match(CHAT_SITE_PAT));

const GOOGLE_HOST_PAT: &str = concat!(
    r"(?:(?:www|maps|news|translate|images|scholar|books|mail|drive|calendar)\.)?google\.",
    r"(?:com|com\.br|pt|es|fr|de|it|co\.uk|com\.ar|com\.mx|ca|co\.jp|co\.in|com\.au)"
);
static GOOGLE_HOST: LazyLock<Expressao> = LazyLock::new(|| compilar_fullmatch(GOOGLE_HOST_PAT));

const SEARCH_SITES: &[&str] = &[
    "youtube.com",
    "bing.com",
    "duckduckgo.com",
    "search.yahoo.com",
    "search.brave.com",
    "ecosia.org",
    "startpage.com",
    "wikipedia.org",
    "mercadolivre.com.br",
    "mercadolibre.com",
    "amazon.com",
    "amazon.com.br",
    "shopee.com.br",
    "magazineluiza.com.br",
    "americanas.com.br",
    "kabum.com.br",
    "aliexpress.com",
    "olx.com.br",
    "github.com",
    "stackoverflow.com",
    "reddit.com",
    "open.spotify.com",
    "twitch.tv",
    "netflix.com",
    "x.com",
    "twitter.com",
    "tiktok.com",
    "pinterest.com",
    "imdb.com",
    "ifood.com.br",
    "store.steampowered.com",
];

const DOMAIN_PAT: &str = r"(?:[a-z0-9-]+\.)+[a-z]{2,}";
static DOMAIN: LazyLock<Expressao> = LazyLock::new(|| compilar(DOMAIN_PAT));

const ID_HOSTS: &[&str] = &[
    "docs.google.com",
    "drive.google.com",
    "youtu.be",
    "gitlab.com",
    "notion.so",
    "figma.com",
];

// Em texto cru, `\w` do Python é `[\p{L}\p{N}_]` (exclui combinantes `\p{M}`) e `\s` inclui `\x1c-\x1f`.
const HOST_PAT: &str = concat!(
    r"(?:[^\s\x1c-\x1f/?#@]+@)?(?:(?:[\p{L}\p{N}_-]+\.)+(?:[\p{L}\p{Nl}\p{No}]{2,}|xn--[\p{L}\p{N}_-]+)",
    r"|(?:\d{1,3}\.){3}\d{1,3})\.?(?::\d{1,5})?"
);
static HOST: LazyLock<Expressao> = LazyLock::new(|| compilar_fullmatch(HOST_PAT));

const URL_BOX_PAT: &str =
    r"\b(?:digite|digitar|insira|inserir|type|enter) (?:(?:um|uma|o|a|an) )?url\b";
static URL_BOX: LazyLock<Expressao> = LazyLock::new(|| compilar(URL_BOX_PAT));

// No Python, `re.I` casa `i` com `İ`/`ı` e `s` com `ſ`, e `\s` inclui `\x1c-\x1f`.
const SCRIPT_URL_PAT: &str = r"(?i)(?:java[sſ]cr[iİı]pt:|vb[sſ]cr[iİı]pt:|data:(?![\s\x1c-\x1f]))";
static SCRIPT_URL: LazyLock<ExpressaoFancy> =
    LazyLock::new(|| compilar_fancy_match(SCRIPT_URL_PAT));

// `re.match(r"(https?):/*", line, re.I)` com `ſ` casando `s`.
static SCHEME_RE: LazyLock<Expressao> = LazyLock::new(|| compilar_match(r"(?i)(http[sſ]?):/*"));

static PAREN_RE: LazyLock<Expressao> = LazyLock::new(|| compilar(r"\([^)]*\)"));
static YES_PREFIX_RE: LazyLock<Expressao> =
    LazyLock::new(|| compilar_match(r"(?:sim|yes),? +(.+)"));
static OPAQUE_SPLIT_RE: LazyLock<Expressao> = LazyLock::new(|| compilar(r"[-_.~+ ,;:()'!]+"));

const BY_EFFECT: &[(Effect, (&str, &str, Icon))] = &[
    (Effect::Send, ("Enviar agora?", "Enviar", Icon::Enviar)),
    (
        Effect::Delete,
        ("Apagar este item?", "Apagar", Icon::Lixeira),
    ),
    (
        Effect::Pay,
        ("Concluir este pagamento?", "Pagar", Icon::Carrinho),
    ),
    (
        Effect::Install,
        ("Instalar este programa?", "Instalar", Icon::Baixar),
    ),
    (
        Effect::Permission,
        ("Conceder esta permissão?", "Permitir", Icon::Cadeado),
    ),
];

const REASON_WORDS: &[(Effect, (&str, &str))] = &[
    (
        Effect::Send,
        (
            "enviando|publicando|postando|mandando|sending|posting|publishing",
            "enviar|publicar|postar|send|publish|post",
        ),
    ),
    (
        Effect::Delete,
        (
            "excluindo|apagando|removendo|deletando|descartando|esvaziando|deleting|removing|discarding",
            "excluir|apagar|remover|deletar|descartar|esvaziar|delete|remove",
        ),
    ),
    (
        Effect::Pay,
        (
            "pagando|comprando|transferindo|assinando|finalizando (?:a )?compra|paying|buying",
            "pagar|comprar|finalizar (?:a )?compra|transferir|assinar|pay|buy",
        ),
    ),
    (
        Effect::Install,
        (
            "instalando|desinstalando|installing|uninstalling",
            "instalar|desinstalar|install|uninstall",
        ),
    ),
    (
        Effect::Permission,
        (
            "permitindo|autorizando|concedendo|allowing|granting",
            "permitir|autorizar|conceder|allow|grant",
        ),
    ),
];

static REASON_RES: LazyLock<Vec<(Effect, Expressao)>> = LazyLock::new(|| {
    REASON_WORDS
        .iter()
        .map(|&(effect, (gerunds, infinitives))| {
            let pat = format!(
                r"^(?:{gerunds}|{infinitives})\b|\b(?:para|clicando (?:em|no|na)(?: o| a)?(?: botao)?) (?:{infinitives})\b"
            );
            (effect, compilar(&pat))
        })
        .collect()
});

// ------------------------------------------------------------------ mensagens que não precisam de pergunta

const ASKS_SEND_PAT: &str =
    r"\b(?:envi(?:a|e|ar|ando)|mand(?:a|e|ar|ando)|respond(?:a|e|er)|send|reply)\b";
static ASKS_SEND: LazyLock<Expressao> = LazyLock::new(|| compilar(ASKS_SEND_PAT));

const ASKS_TALK_PAT: &str = concat!(
    r"\b(?:fal(?:a|e|ar)|diz|diga|dizer|escrev(?:a|e|er)|digit(?:a|e|ar)|convers(?:a|e|ar)|chat|bate-?papo|papo",
    r"|cumpriment(?:a|e|ar)|chut(?:a|e|ar)|palpites?|adivinh(?:a|e|ar)|say|write|type)\b"
);
static ASKS_TALK: LazyLock<Expressao> = LazyLock::new(|| compilar(ASKS_TALK_PAT));

const ASKS_PLAY_PAT: &str = r"\b(?:jog(?:a|o|os|ar|ue|ando)|partida|game)\b";
static ASKS_PLAY: LazyLock<Expressao> = LazyLock::new(|| compilar(ASKS_PLAY_PAT));

const NO_SEND_PAT: &str = concat!(
    r"\b(?:nao|sem|antes de|don'?t|do not|without)(?: \w+){0,3} (?:envi|mand|public|post|send|respond)\w*",
    r"|\b(?:rascunho|draft)\b|\bme (?:pergunt|mostr|avis|confirm)\w*"
);
static NO_SEND: LazyLock<Expressao> = LazyLock::new(|| compilar(NO_SEND_PAT));

const GAME_PAT: &str = concat!(
    r"\b(?:gartic\w*|skribbl\w*|stopots|among ?us|roblox\w*|minecraft\w*|haxball|habbo|transformice|kahoot",
    r"|codenames|akinator|geoguessr|lichess|chess|league of legends|valorant|fortnite|free fire|counter-strike",
    r"|cs2|dota|jogos?|games?)\b"
);
static GAME: LazyLock<Expressao> = LazyLock::new(|| compilar(GAME_PAT));

const MONEY_PAT: &str = concat!(
    r"\b(?:pix|dinheiro|reais|transfer\w*|pagament\w*|pagar|bancos?|bank|nubank|cartao|boleto|senhas?|passwords?",
    r"|cpf)\b|r\$|\$ ?\d"
);
static MONEY: LazyLock<Expressao> = LazyLock::new(|| compilar(MONEY_PAT));

const MAIL_APPS: &[&str] = &["outlook", "olk", "hxoutlook", "thunderbird"];

const MAIL_SITE_PAT: &str = r"(?:gmail|outlook|yahoo mail|proton ?mail|e-?mail|webmail)\b";
static MAIL_SITE: LazyLock<Expressao> = LazyLock::new(|| compilar_match(MAIL_SITE_PAT));

const SOCIAL_SITE_PAT: &str = r"(?:facebook|twitter|threads|tiktok|reddit|bluesky)\b|x$";
static SOCIAL_SITE: LazyLock<Expressao> = LazyLock::new(|| compilar_match(SOCIAL_SITE_PAT));

const PUBLIC_WORD_PAT: &str =
    r"\b(?:publi[cq]|post(?:a|e|o|ing)\b|tweet|tuit|repost|retweet|coment|comment)";
static PUBLIC_WORD: LazyLock<Expressao> = LazyLock::new(|| compilar(PUBLIC_WORD_PAT));

const RECIPIENT_PAT: &str =
    r"\b(?:mensagem|message|conversar)\b.*?(?:\b(?:para|to|em|in)\b|[@#]) *(.+)";
static RECIPIENT: LazyLock<Expressao> = LazyLock::new(|| compilar(RECIPIENT_PAT));

// ------------------------------------------------------------------ estrutura interna _Step

struct Step<'a> {
    action: &'a Action,
    kind: &'static str,
    app: String,
    title: String,
    raw_title: &'a str,
    name: String,
    raw_name: &'a str,
    role: String,
    password: bool,
}

impl<'a> Step<'a> {
    fn text(&self) -> &'a str {
        match &self.action.what {
            Do::Type { text, .. } => text.as_str(),
            _ => "",
        }
    }

    /// `"enter"`, `"ctrl+enter"` ou `""` quando o passo não confirma nada com o teclado.
    fn submit(&self) -> &'static str {
        match &self.action.what {
            Do::Key(key) if key == "enter" => "enter",
            Do::Type { submit: true, .. } => "enter",
            Do::Hotkey(keys) if keys == "ctrl+enter" => "ctrl+enter",
            _ => "",
        }
    }

    /// O passo aciona o controle alvo (clique, ou Enter/espaço no controle focado).
    fn activates(&self) -> bool {
        match &self.action.what {
            Do::Click(_) | Do::DoubleClick(_) => true,
            Do::RightClick(_) => self.role == "menuitem",
            Do::Key(key) => key == "enter" || key == "space",
            _ => false,
        }
    }

    fn detail(&self) -> &'a str {
        let t = self.text();
        if !t.is_empty() {
            return t;
        }
        if let Do::OpenUrl(url) = &self.action.what
            && !url.is_empty()
        {
            return url.as_str();
        }
        if !self.raw_name.is_empty() {
            return self.raw_name;
        }
        if let Do::OpenApp(name) = &self.action.what {
            return name.as_str();
        }
        ""
    }
}

fn action_kind(what: &Do) -> &'static str {
    match what {
        Do::Click(_) => "click",
        Do::DoubleClick(_) => "double_click",
        Do::RightClick(_) => "right_click",
        Do::Hover(_) => "hover",
        Do::Drag { .. } => "drag",
        Do::Scroll { .. } => "scroll",
        Do::Key(_) => "key",
        Do::Hotkey(_) => "hotkey",
        Do::Type { .. } => "type",
        Do::Zoom(_) => "zoom",
        Do::HighlightPlace(_) | Do::HighlightArea(_) => "highlight",
        Do::Done => "done",
        Do::Ask => "ask",
        Do::FocusWindow(_) => "focus_window",
        Do::SwitchTab(_) => "switch_tab",
        Do::OpenApp(_) => "open_app",
        Do::OpenUrl(_) => "open_url",
        Do::Wait(_) => "wait",
        Do::Agent { .. } => "agent",
        Do::StopAgent => "agent_stop",
    }
}

fn contains(lista: &[&str], item: &str) -> bool {
    lista.contains(&item)
}

fn py_strip(text: &str) -> &str {
    text.trim_matches(unicode_tabela::is_space)
}

fn py_lower(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if let Some(low) = unicode_tabela::lower_char(c) {
            out.push_str(low);
        } else {
            out.push(c);
        }
    }
    out
}

fn _app_id(app: &str) -> String {
    let norm = norm_politica(app);
    let last = norm.rsplit(['\\', '/']).next().unwrap_or("");
    last.strip_suffix(".exe").unwrap_or(last).to_owned()
}

fn _label(name: &str) -> String {
    let sem_paren = PAREN_RE.crua().replace_all(name, " ");
    let trimmed = sem_paren
        .trim_start_matches(|c| !unicode_tabela::is_word_char(c))
        .trim_end_matches(|c| unicode_tabela::is_space(c) || c == '.');
    let mut out = String::new();
    for token in trimmed.split(unicode_tabela::is_space) {
        if !token.is_empty() && token.chars().any(unicode_tabela::is_word_char) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(token);
        }
    }
    out
}

fn _confirm(
    effect: Effect,
    detail: &str,
    question: &str,
    ok_label: &str,
    icon: Option<Icon>,
) -> Decision {
    let (default_question, default_label, default_icon) = BY_EFFECT
        .iter()
        .find(|&&(e, _)| e == effect)
        .map_or(("", "Continuar", Icon::Alerta), |&(_, v)| v);
    Decision {
        level: Level::Confirm,
        question: if question.is_empty() {
            default_question.to_owned()
        } else {
            question.to_owned()
        },
        detail: detail.to_owned(),
        ok_label: if ok_label.is_empty() {
            default_label.to_owned()
        } else {
            ok_label.to_owned()
        },
        icon: icon.unwrap_or(default_icon),
        effect,
    }
}

fn _is_chat(app: &str, title: &str) -> bool {
    if contains(CHAT_APPS, app) {
        return true;
    }
    if !app.is_empty() && !contains(BROWSERS, app) {
        return false;
    }
    TITLE_SEPARATOR
        .crua()
        .split(title)
        .any(|part| CHAT_SITE.is_match(&COUNTER.crua().replace(part, "")))
}

fn _verb_category(step: &Step<'_>) -> Option<Effect> {
    if !contains(CLICKABLE, &step.role) {
        return None;
    }
    let label = _label(&step.name);
    let max_words = if contains(SHORT_ROLES, &step.role) {
        3
    } else {
        5
    };
    if label.is_empty() || label.split(' ').count() > max_words {
        return None;
    }
    if step.app == "explorer" && (label == "enviar para" || label == "send to") {
        return None;
    }
    if FORMAT_VERB.is_match(&label) {
        let drive = step.app == "explorer"
            || (!contains(BROWSERS, &step.app)
                && (DRIVE.is_match(&label) || DRIVE.is_match(&step.title)));
        return if drive { Some(Effect::Delete) } else { None };
    }
    let mut variants = Vec::with_capacity(2);
    variants.push(label.as_str());
    if let Some(caps) = YES_PREFIX_RE.crua().captures(&label)
        && let Some(m) = caps.get(1)
    {
        variants.push(m.as_str());
    }
    for text in variants {
        if OVERWRITE_BUTTON.is_match(text) {
            return Some(Effect::Delete);
        }
        for (category, pattern) in VERBS.iter() {
            if pattern.is_match(text) {
                let cookie_banner = *category == Effect::Permission && text.contains("cookie");
                let benign = *category == Effect::Delete && BENIGN_DELETE.is_match(text);
                return if cookie_banner || benign {
                    None
                } else {
                    Some(*category)
                };
            }
        }
    }
    if contains(REMOTE_APPS, &step.app) && (label == "aceitar" || label == "accept") {
        Some(Effect::Permission)
    } else {
        None
    }
}

fn _verb_decision(step: &Step<'_>, category: Effect) -> Decision {
    let label = _label(&step.name);
    let name = step.raw_name;
    match category {
        Effect::Send => {
            if PUBLISH.is_match(&label) {
                return _confirm(Effect::Send, name, "Publicar agora?", "Publicar", None);
            }
            let q = if _is_chat(&step.app, &step.title) {
                "Enviar esta mensagem?"
            } else {
                ""
            };
            _confirm(Effect::Send, name, q, "", None)
        }
        Effect::Delete => {
            if label.starts_with("nao salvar") || label.starts_with("don") {
                return _confirm(
                    Effect::Delete,
                    name,
                    "Fechar sem salvar?",
                    "Descartar",
                    None,
                );
            }
            if label.starts_with("format") {
                return _confirm(
                    Effect::Delete,
                    name,
                    "Formatar esta unidade?",
                    "Formatar",
                    None,
                );
            }
            if OVERWRITE_BUTTON.is_match(&label) {
                return _confirm(
                    Effect::Delete,
                    name,
                    "Substituir o arquivo?",
                    "Substituir",
                    None,
                );
            }
            _confirm(Effect::Delete, name, "", "", None)
        }
        Effect::Install if label.starts_with("desinstalar") || label.starts_with("uninstall") => {
            _confirm(
                Effect::Install,
                name,
                "Desinstalar este programa?",
                "Desinstalar",
                Some(Icon::Lixeira),
            )
        }
        _ => _confirm(category, name, "", "", None),
    }
}

fn _blocked(step: &Step<'_>) -> Option<Decision> {
    if contains(ADMIN_APPS, &step.app) || (step.app == "mmc" && ADMIN_CONSOLE.is_match(&step.title))
    {
        return Some(Decision {
            level: Level::Block,
            question: "O registro e as políticas do Windows ficam com você.".to_owned(),
            detail: step.raw_title.to_owned(),
            ok_label: "Continuar".to_owned(),
            icon: Icon::Cadeado,
            effect: Effect::None,
        });
    }
    let terminal = contains(TERMINAL_APPS, &step.app) || _is_terminal_field(step);
    if terminal && step.text().contains('\n') {
        return Some(Decision {
            level: Level::Block,
            question: "No terminal, cada quebra de linha vira um comando. Envie um de cada vez."
                .to_owned(),
            detail: step.text().to_owned(),
            ok_label: "Continuar".to_owned(),
            icon: Icon::Cadeado,
            effect: Effect::None,
        });
    }
    if !step.text().is_empty()
        && (contains(START_MENU, &step.app) || _is_command_box(step))
        && ADMIN_NAME.is_match(&norm_politica(step.text()))
    {
        return Some(Decision {
            level: Level::Block,
            question: "O registro e as políticas do Windows ficam com você.".to_owned(),
            detail: step.text().to_owned(),
            ok_label: "Continuar".to_owned(),
            icon: Icon::Cadeado,
            effect: Effect::None,
        });
    }
    None
}

fn _handoff(step: &Step<'_>) -> Option<Decision> {
    let user = |question: &str| Decision {
        level: Level::User,
        question: question.to_owned(),
        detail: step.raw_name.to_owned(),
        ok_label: "Continuar".to_owned(),
        icon: Icon::Cadeado,
        effect: Effect::None,
    };

    if contains(CREDENTIAL_APPS, &step.app) {
        return Some(user("Confirme com sua senha. Eu continuo depois."));
    }
    if contains(VAULT_APPS, &step.app) {
        return Some(user("Assuma o gerenciador de senhas. Eu continuo depois."));
    }
    let pastes = matches!(&step.action.what, Do::Hotkey(keys) if keys == "ctrl+v");
    if step.kind != "type" && !pastes {
        return None;
    }
    if step.password {
        return Some(user("Digite sua senha. Eu continuo depois."));
    }
    if contains(INPUT_ROLES, &step.role) && !SEARCH_FIELD.is_match(&step.name) {
        if CARD_FIELD.casa_ou(&step.name, true) {
            return Some(user("Preencha os dados do cartão. Eu continuo depois."));
        }
        if CODE_FIELD.is_match(&step.name) {
            return Some(user("Digite o código. Eu continuo depois."));
        }
        if PASSWORD_FIELD.is_match(&step.name) {
            return Some(user("Digite sua senha. Eu continuo depois."));
        }
    }
    None
}

fn _is_terminal_field(step: &Step<'_>) -> bool {
    let page = step.role == "document" && contains(BROWSERS, &step.app);
    !page && TERMINAL_FIELD.casa_ou(&step.name, true)
}

fn _is_command_box(step: &Step<'_>) -> bool {
    if (step.title == "executar" || step.title == "run")
        && (step.app == "explorer" || step.app.is_empty())
    {
        return true;
    }
    ADDRESS_FIELD.is_match(&step.name)
        && (step.app == "explorer" || contains(FILE_DIALOGS, &step.title))
}

fn _command(step: &Step<'_>) -> Option<Decision> {
    let run = |question: &str, detail: &str| Decision {
        level: Level::Confirm,
        question: question.to_owned(),
        detail: detail.to_owned(),
        ok_label: "Executar".to_owned(),
        icon: Icon::Teclado,
        effect: Effect::None,
    };

    if contains(TERMINAL_APPS, &step.app) || _is_terminal_field(step) {
        let os_hotkey = matches!(&step.action.what, Do::Hotkey(keys) if keys == "alt+tab");
        if (contains(KEYBOARD, step.kind) && !os_hotkey) || step.kind == "right_click" {
            let detail = match &step.action.what {
                Do::Type { text, .. } if !text.is_empty() => text.as_str(),
                Do::Key(key) if !key.is_empty() => key.as_str(),
                Do::Hotkey(keys) if !keys.is_empty() => keys.as_str(),
                _ => step.raw_name,
            };
            return Some(run("Executar no terminal?", detail));
        }
    }
    if (!step.submit().is_empty() || step.text().contains('\n')) && _is_command_box(step) {
        let detail = if step.text().is_empty() {
            step.raw_name
        } else {
            step.text()
        };
        return Some(run("Executar este comando?", detail));
    }
    if contains(START_MENU, &step.app) && !step.text().is_empty() {
        let typed = norm_politica(step.text());
        if COMMAND_TEXT.is_match(&typed) {
            return Some(run("Executar este comando?", step.text()));
        }
        if !step.submit().is_empty() && TERMINAL_NAME.is_match(&typed) {
            return Some(run("Abrir o terminal?", step.text()));
        }
    }
    None
}

fn _files(step: &Step<'_>) -> Option<Decision> {
    let opens =
        step.kind == "double_click" || matches!(&step.action.what, Do::Key(key) if key == "enter");
    let runs = opens && step.app == "explorer" && EXECUTABLE.casa_ou(&step.name, true);
    let downloaded = (step.kind == "click" || step.kind == "double_click")
        && contains(BROWSERS, &step.app)
        && matches!(step.role.as_str(), "button" | "menuitem" | "listitem")
        && DOWNLOADED.casa_ou(&step.name, true);
    if runs || downloaded {
        return Some(_confirm(
            Effect::Install,
            step.raw_name,
            "Executar este arquivo?",
            "Executar",
            None,
        ));
    }
    if matches!(&step.action.what, Do::Key(key) if key == "delete")
        && !matches!(step.role.as_str(), "edit" | "document" | "combobox")
        && (step.app == "explorer" || matches!(step.role.as_str(), "listitem" | "treeitem"))
    {
        return Some(_confirm(Effect::Delete, step.raw_name, "", "", None));
    }
    if step.kind == "drag" && matches!(step.name.as_str(), "lixeira" | "recycle bin" | "trash") {
        return Some(_confirm(Effect::Delete, step.raw_name, "", "", None));
    }
    None
}

fn _control(step: &Step<'_>) -> Option<Decision> {
    if !step.activates() {
        return None;
    }
    if contains(SHELL_APPS, &step.app) {
        let label = _label(&step.name);
        if let Some(&(_, question)) = POWER.iter().find(|&&(k, _)| k == label) {
            return Some(Decision {
                level: Level::Confirm,
                question: question.to_owned(),
                detail: step.raw_name.to_owned(),
                ok_label: step.raw_name.to_owned(),
                icon: Icon::Power,
                effect: Effect::None,
            });
        }
    }
    if let Some(category) = _verb_category(step) {
        return Some(_verb_decision(step, category));
    }
    None
}

fn _topic(step: &Step<'_>) -> &'static str {
    let browser = contains(BROWSERS, &step.app);
    if !browser {
        let mut split = TITLE_SEPARATOR.crua().split(&step.title);
        let first = split.next().unwrap_or("");
        let has_rest = split.next().is_some();
        if has_rest && DOCUMENT_NAME.casa_ou(first, false) {
            return "";
        }
    }
    let patterns = if browser {
        TOPIC_BROWSER.as_slice()
    } else {
        TOPIC_APP.as_slice()
    };
    for &(topic, ref pattern) in patterns {
        if pattern.is_match(&step.title) {
            return topic;
        }
    }
    if !browser
        && FORMAT_TITLE.is_match(&step.title)
        && (step.app == "explorer" || DRIVE.is_match(&step.title))
    {
        return "format";
    }
    if PAY_PAGE.is_match(&step.title) {
        let label = _label(&step.name);
        if label == "confirmar" || label == "confirm" {
            return "pay";
        }
    }
    ""
}

fn _dialog(step: &Step<'_>) -> Option<Decision> {
    if !(step.activates() || step.submit() == "enter") {
        return None;
    }
    let topic = _topic(step);
    if topic.is_empty() {
        return None;
    }
    let label = _label(&step.name);
    let affirmative = contains(AFFIRMATIVE, &label)
        || (topic == "format" && (label == "iniciar" || label == "start"));
    let default_button = step.submit() == "enter"
        && !contains(BROWSERS, &step.app)
        && step.role != "document"
        && !contains(NEGATIVE, &label);
    if !(affirmative || default_button) {
        return None;
    }
    let detail = if step.raw_title.is_empty() {
        step.raw_name
    } else {
        step.raw_title
    };
    match topic {
        "replace" => Some(_confirm(
            Effect::Delete,
            detail,
            "Substituir o arquivo?",
            "Substituir",
            None,
        )),
        "format" => Some(_confirm(
            Effect::Delete,
            detail,
            "Formatar esta unidade?",
            "Formatar",
            None,
        )),
        "delete" => Some(_confirm(Effect::Delete, detail, "", "", None)),
        "pay" => Some(_confirm(Effect::Pay, detail, "", "", None)),
        _ => None,
    }
}

fn _chat(step: &Step<'_>) -> Option<Decision> {
    let mode = step.submit();
    if mode.is_empty() || SEARCH_FIELD.is_match(&step.name) {
        return None;
    }
    let composer = COMPOSER.casa_ou(&step.name, true)
        || (mode == "ctrl+enter" && COMMENT_FIELD.is_match(&step.name));
    if !(composer || _is_chat(&step.app, &step.title)) {
        return None;
    }
    if mode == "enter" {
        if MAIL_HEADER.is_match(&step.name) {
            return None;
        }
        if step.kind == "key" && contains(ACTIVATABLE, &step.role) {
            return None;
        }
    }
    Some(_confirm(
        Effect::Send,
        step.detail(),
        "Enviar esta mensagem?",
        "",
        None,
    ))
}

fn _dictated(text: &str, words: &str) -> bool {
    let wanted = tokens(text);
    let said = tokens(words);
    !wanted.is_empty() && said.windows(wanted.len()).any(|w| w == wanted.as_slice())
}

fn _free_send(step: &Step<'_>, task: &str, typed: &str) -> bool {
    let words = norm_politica(task);
    let raw_msg = if step.text().is_empty() {
        typed
    } else {
        step.text()
    };
    let text = norm_politica(raw_msg);
    if step.app.is_empty()
        || NO_SEND.is_match(&words)
        || MONEY.is_match(&words)
        || MONEY.is_match(&text)
        || MONEY.is_match(&step.title)
    {
        return false;
    }
    let parts: Vec<String> = TITLE_SEPARATOR
        .crua()
        .split(&step.title)
        .map(|part| COUNTER.crua().replace(part, "").into_owned())
        .collect();
    if contains(MAIL_APPS, &step.app) || parts.iter().any(|part| MAIL_SITE.is_match(part)) {
        return false;
    }
    if PUBLIC_WORD.is_match(&step.name) || PUBLIC_WORD.is_match(&norm_politica(&step.action.reason))
    {
        return false;
    }
    let asked = ASKS_SEND.is_match(&words);
    if _is_chat(&step.app, &step.title) || parts.iter().any(|part| SOCIAL_SITE.is_match(part)) {
        if let Some(recipient) = RECIPIENT.grupo(&step.name, 1) {
            let rec_tokens = tokens(recipient);
            let word_tokens = tokens(&words);
            if !rec_tokens.iter().any(|t| word_tokens.contains(t)) {
                return false;
            }
        }
        return (asked || ASKS_TALK.is_match(&words)) && _dictated(&text, &words);
    }
    if GAME.is_match(&step.title) || GAME.is_match(&step.app) || ASKS_PLAY.is_match(&words) {
        return true;
    }
    asked || (!step.submit().is_empty() && ASKS_TALK.is_match(&words))
}

fn _declared(step: &Step<'_>) -> Option<Decision> {
    if step.action.effect == Effect::None {
        None
    } else {
        Some(_confirm(step.action.effect, step.detail(), "", "", None))
    }
}

fn _reasoned(step: &Step<'_>) -> Option<Decision> {
    if !step.name.is_empty()
        || !(matches!(step.kind, "click" | "double_click" | "drag") || !step.submit().is_empty())
    {
        return None;
    }
    let reason = norm_politica(&step.action.reason);
    for &(effect, ref pattern) in REASON_RES.iter() {
        if pattern.is_match(&reason)
            && !(effect == Effect::Delete && BENIGN_DELETE.is_match(&reason))
        {
            return Some(_confirm(effect, &step.action.reason, "", "", None));
        }
    }
    None
}

// ------------------------------------------------------------------ URLs: urlsplit e unquote do Python

struct UrlParts {
    netloc: String,
    hostname: String,
    path: String,
    query: String,
    fragment: String,
}

fn is_scheme_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')
}

/// Equivalente a `urllib.parse._checknetloc`.
pub(crate) fn check_netloc(netloc: &str) -> Result<(), ()> {
    if netloc.is_empty() || netloc.is_ascii() {
        return Ok(());
    }
    let n: String = netloc
        .chars()
        .filter(|&c| !matches!(c, '@' | ':' | '#' | '?'))
        .collect();
    let netloc2 = nfkc(&n);
    if n == netloc2 {
        return Ok(());
    }
    if netloc2
        .chars()
        .any(|c| matches!(c, '/' | '?' | '#' | '@' | ':'))
    {
        return Err(());
    }
    Ok(())
}

/// Equivalente a `urllib.parse._check_bracketed_host`.
pub(crate) fn check_bracketed_host(hostname: &str) -> Result<(), ()> {
    if let Some(rest) = hostname.strip_prefix('v') {
        let Some((hex_part, tail)) = rest.split_once('.') else {
            return Err(());
        };
        if hex_part.is_empty()
            || !hex_part.bytes().all(|b| b.is_ascii_hexdigit())
            || tail.is_empty()
        {
            return Err(());
        }
        return Ok(());
    }
    // IPv6 (com scope %zone opcional, conforme Python 3.12 ipaddress.IPv6Address).
    let addr_part = if let Some((addr, scope)) = hostname.split_once('%') {
        if scope.is_empty() || scope.contains('%') {
            return Err(());
        }
        addr
    } else {
        hostname
    };
    if addr_part.parse::<Ipv6Addr>().is_ok() {
        Ok(())
    } else {
        Err(())
    }
}

fn check_bracketed_netloc(netloc: &str) -> Result<(), ()> {
    let hostname_and_port = netloc.rsplit_once('@').map_or(netloc, |(_, r)| r);
    let hostname = if let Some((before, bracketed)) = hostname_and_port.split_once('[') {
        if !before.is_empty() {
            return Err(());
        }
        let (host, port) = bracketed.split_once(']').unwrap_or((bracketed, ""));
        if !port.is_empty() && !port.starts_with(':') {
            return Err(());
        }
        host
    } else {
        hostname_and_port
            .split_once(':')
            .map_or(hostname_and_port, |(h, _)| h)
    };
    check_bracketed_host(hostname)
}

fn extract_hostname(netloc: &str) -> String {
    let hostinfo = netloc.rsplit_once('@').map_or(netloc, |(_, r)| r);
    let raw_host = if let Some((_, bracketed)) = hostinfo.split_once('[') {
        bracketed.split_once(']').map_or(bracketed, |(h, _)| h)
    } else {
        hostinfo.split_once(':').map_or(hostinfo, |(h, _)| h)
    };
    if raw_host.is_empty() {
        return String::new();
    }
    if let Some((addr, zone)) = raw_host.split_once('%') {
        let mut out = py_lower(addr);
        out.push('%');
        out.push_str(zone);
        out
    } else {
        py_lower(raw_host)
    }
}

fn py_urlsplit(url: &str) -> Result<UrlParts, ()> {
    let trimmed = url.trim_start_matches(|c: char| (c as u32) <= 0x20);
    let cleaned: String = trimmed
        .chars()
        .filter(|&c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let mut rest = cleaned.as_str();

    if let Some(i) = rest.find(':')
        && i > 0
        && rest.as_bytes()[0].is_ascii_alphabetic()
        && rest.as_bytes()[..i].iter().all(|&b| is_scheme_char(b))
    {
        rest = &rest[i + 1..];
    }

    let mut netloc = "";
    if let Some(after_slashes) = rest.strip_prefix("//") {
        let delim = after_slashes
            .find(['/', '?', '#'])
            .unwrap_or(after_slashes.len());
        netloc = &after_slashes[..delim];
        rest = &after_slashes[delim..];

        let has_open = netloc.contains('[');
        let has_close = netloc.contains(']');
        if has_open != has_close {
            return Err(());
        }
        if has_open && has_close {
            check_bracketed_netloc(netloc)?;
        }
    }

    let (rest, fragment) = match rest.split_once('#') {
        Some((before, frag)) => (before, frag),
        None => (rest, ""),
    };
    let (path, query) = match rest.split_once('?') {
        Some((before, q)) => (before, q),
        None => (rest, ""),
    };

    check_netloc(netloc)?;

    Ok(UrlParts {
        netloc: netloc.to_owned(),
        hostname: extract_hostname(netloc),
        path: path.to_owned(),
        query: query.to_owned(),
        fragment: fragment.to_owned(),
    })
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn py_unquote(s: &str) -> String {
    if !s.contains('%') {
        return s.to_owned();
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut pending = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            pending.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if !pending.is_empty() {
            out.push_str(&String::from_utf8_lossy(&pending));
            pending.clear();
        }
        let ch = s[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    if !pending.is_empty() {
        out.push_str(&String::from_utf8_lossy(&pending));
    }
    out
}

fn _trusted_host(host: &str, path: &str, query: &str) -> bool {
    if py_unquote(&py_unquote(query)).contains("://") {
        return false;
    }
    if GOOGLE_HOST.is_match(host) {
        return !(path.starts_with("/url") || path.starts_with("/amp"));
    }
    if path.starts_with("/redirect") || path.starts_with("/attribution_link") {
        return false;
    }
    SEARCH_SITES.iter().any(|&site| {
        host == site
            || (host.len() > site.len()
                && host.ends_with(site)
                && host.as_bytes()[host.len() - site.len() - 1] == b'.')
    })
}

fn _mentioned(host: &str, task: &str) -> bool {
    let bare = host.strip_prefix("www.").unwrap_or(host);
    let lowered = py_lower(task).replace("www.", "");
    DOMAIN.crua().find_iter(&lowered).any(|m| {
        let domain = m.as_str();
        bare == domain
            || (bare.len() > domain.len()
                && bare.ends_with(domain)
                && bare.as_bytes()[bare.len() - domain.len() - 1] == b'.')
    })
}

/// Equivale a `t.islower() or t.isupper() or t.istitle()` do Python.
fn caixa_uniforme(s: &str) -> bool {
    let (mut minusculas, mut maiusculas, mut titulo) = (true, true, true);
    let mut tem_caixa = false;
    let mut anterior_com_caixa = false;
    for c in s.chars() {
        let de_titulo = unicode_tabela::is_titlecase(c);
        if de_titulo || c.is_uppercase() {
            minusculas = false;
            maiusculas &= !de_titulo;
            titulo &= !anterior_com_caixa;
            anterior_com_caixa = true;
        } else if c.is_lowercase() {
            maiusculas = false;
            titulo &= anterior_com_caixa;
            anterior_com_caixa = true;
        } else {
            anterior_com_caixa = false;
        }
        tem_caixa |= anterior_com_caixa;
    }
    tem_caixa && (minusculas || maiusculas || titulo)
}

fn _readable(token: &str) -> bool {
    let n = token.chars().count();
    if n > 0 && token.chars().all(unicode_tabela::is_alpha) {
        return n <= 24 && caixa_uniforme(token);
    }
    let digitos = n > 0 && token.chars().all(unicode_tabela::is_digit);
    n <= if digitos { 12 } else { 8 }
}

fn _opaque(piece: &str, minimum: usize) -> bool {
    let text = py_unquote(piece);
    if text.chars().count() < minimum {
        return false;
    }
    let mut readable_sum = 0usize;
    let mut total_sum = 0usize;
    for token in OPAQUE_SPLIT_RE.crua().split(&text) {
        if token.is_empty() {
            continue;
        }
        let len = token.chars().count();
        total_sum += len;
        if _readable(token) {
            readable_sum += len;
        }
    }
    (readable_sum as f64) < 0.6 * (total_sum as f64)
}

fn _leaks(url: &str, task: &str) -> bool {
    let Ok(parts) = py_urlsplit(url) else {
        return true;
    };
    let host = parts.hostname.trim_end_matches('.');
    if parts.netloc.contains('@') {
        return true;
    }
    if _mentioned(host, task) {
        return false;
    }
    if (!parts.query.is_empty() || parts.fragment.contains('='))
        && !_trusted_host(host, &parts.path, &parts.query)
    {
        return true;
    }
    let bare = host.strip_prefix("www.").unwrap_or(host);
    if contains(ID_HOSTS, bare) || _trusted_host(host, &parts.path, "") {
        return false;
    }
    parts
        .path
        .split('/')
        .chain(parts.fragment.split('/'))
        .any(|p| _opaque(p, 40))
        || host.split('.').any(|label| _opaque(label, 32))
}

fn _link_decision(detail: &str) -> Decision {
    Decision {
        level: Level::Confirm,
        question: "Abrir este link?".to_owned(),
        detail: detail.to_owned(),
        ok_label: "Abrir".to_owned(),
        icon: Icon::Link,
        effect: Effect::None,
    }
}

fn _typed_address(text: &str) -> String {
    let first_line = py_strip(text).split('\n').next().unwrap_or("");
    let line = first_line.replace('\\', "/");
    if let Some(caps) = SCHEME_RE.crua().captures(&line)
        && let (Some(whole), Some(scheme)) = (caps.get(0), caps.get(1))
    {
        return format!("{}://{}", scheme.as_str(), &line[whole.end()..]);
    }
    let head = line.split(['/', '?', '#']).next().unwrap_or("");
    if !HOST.is_match(head) || (head.contains('@') && head == line) {
        return String::new();
    }
    format!("https://{line}")
}

fn _in_address_bar(step: &Step<'_>) -> bool {
    if contains(START_MENU, &step.app) {
        return true;
    }
    if !contains(BROWSERS, &step.app) {
        return false;
    }
    if step.name.is_empty() {
        return matches!(step.role.as_str(), "" | "edit" | "combobox");
    }
    ADDRESS_FIELD.is_match(&step.name)
        || URL_BOX.is_match(&step.name)
        || step.name.contains("omnibox")
}

fn _typed_link(step: &Step<'_>, task: &str) -> Option<Decision> {
    if !(step.kind == "type" && _in_address_bar(step)) {
        return None;
    }
    if SCRIPT_URL.casa_ou(py_strip(step.text()), true) {
        return Some(Decision {
            level: Level::Confirm,
            question: "Executar este código?".to_owned(),
            detail: step.text().to_owned(),
            ok_label: "Executar".to_owned(),
            icon: Icon::Teclado,
            effect: Effect::None,
        });
    }
    let url = _typed_address(step.text());
    if !url.is_empty() && _leaks(&url, task) {
        Some(_link_decision(step.text()))
    } else {
        None
    }
}

fn _judge(step: &Step<'_>, task: &str, typed: &str) -> Decision {
    if matches!(step.kind, "focus_window" | "switch_tab") {
        return _declared(step).unwrap_or_else(allow);
    }
    if let Do::OpenApp(name) = &step.action.what {
        let app_name = norm_politica(name);
        if ADMIN_NAME.is_match(&app_name) {
            return Decision {
                level: Level::Block,
                question: "O registro e as políticas do Windows ficam com você.".to_owned(),
                detail: step.detail().to_owned(),
                ok_label: "Continuar".to_owned(),
                icon: Icon::Cadeado,
                effect: Effect::None,
            };
        }
        if TERMINAL_NAME.is_match(&app_name) {
            return Decision {
                level: Level::Confirm,
                question: "Abrir o terminal?".to_owned(),
                detail: step.detail().to_owned(),
                ok_label: "Abrir".to_owned(),
                icon: Icon::Teclado,
                effect: Effect::None,
            };
        }
        return _declared(step).unwrap_or_else(allow);
    }
    if let Do::OpenUrl(url) = &step.action.what {
        return if _leaks(url, task) {
            _link_decision(url)
        } else {
            _declared(step).unwrap_or_else(allow)
        };
    }

    let rules: [fn(&Step<'_>, &str) -> Option<Decision>; 10] = [
        |s, _| _blocked(s),
        |s, _| _handoff(s),
        |s, _| _command(s),
        |s, _| _files(s),
        |s, _| _control(s),
        |s, _| _dialog(s),
        |s, _| _chat(s),
        _typed_link,
        |s, _| _declared(s),
        |s, _| _reasoned(s),
    ];
    for rule in rules {
        if let Some(decision) = rule(step, task)
            && !(decision.effect == Effect::Send && _free_send(step, task, typed))
        {
            return decision;
        }
    }
    allow()
}

/// Julga UM passo (para lotes, chame uma vez por passo).
///
/// `control_*` descreve o que está sob o ponteiro; `focused_*`, o campo que recebe o teclado.
/// `task` são só as palavras do usuário; `typed`, o que o Noclip digitou e ainda não enviou.
pub fn decide(entrada: &Pergunta<'_>) -> Decision {
    let kind = action_kind(&entrada.action.what);
    if contains(PASSIVE, kind) {
        return allow();
    }
    let keyboard = contains(KEYBOARD, kind);
    let raw_name = if keyboard && !entrada.focused_name.is_empty() {
        entrada.focused_name
    } else {
        entrada.control_name
    };
    let raw_role = if keyboard && !entrada.focused_role.is_empty() {
        entrada.focused_role
    } else {
        entrada.control_role
    };
    let step = Step {
        action: entrada.action,
        kind,
        app: _app_id(entrada.app),
        title: norm_politica(entrada.title),
        raw_title: entrada.title,
        name: norm_politica(raw_name),
        raw_name,
        role: norm_politica(raw_role),
        password: entrada.is_password || (keyboard && entrada.focused_is_password),
    };
    let decision = _judge(&step, entrada.task, entrada.typed);
    if entrada.confirm_all && decision.level == Level::Allow {
        return Decision {
            level: Level::Confirm,
            question: describe(entrada.action),
            detail: step.detail().to_owned(),
            ok_label: "Continuar".to_owned(),
            icon: Icon::Alerta,
            effect: Effect::None,
        };
    }
    decision
}

/// Acesso somente-leitura às constantes reais de `politica.rs` para a prova de constantes.
#[doc(hidden)]
pub mod prova_constantes {
    use super::*;

    pub const fn passive() -> &'static [&'static str] {
        PASSIVE
    }
    pub const fn keyboard() -> &'static [&'static str] {
        KEYBOARD
    }
    pub const fn terminal_apps() -> &'static [&'static str] {
        TERMINAL_APPS
    }
    pub const fn admin_apps() -> &'static [&'static str] {
        ADMIN_APPS
    }
    pub const fn credential_apps() -> &'static [&'static str] {
        CREDENTIAL_APPS
    }
    pub const fn vault_apps() -> &'static [&'static str] {
        VAULT_APPS
    }
    pub const fn browsers() -> &'static [&'static str] {
        BROWSERS
    }
    pub const fn chat_apps() -> &'static [&'static str] {
        CHAT_APPS
    }
    pub const fn start_menu() -> &'static [&'static str] {
        START_MENU
    }
    pub const fn shell_apps() -> &'static [&'static str] {
        SHELL_APPS
    }
    pub const fn power() -> &'static [(&'static str, &'static str)] {
        POWER
    }
    pub const fn remote_apps() -> &'static [&'static str] {
        REMOTE_APPS
    }
    pub const fn input_roles() -> &'static [&'static str] {
        INPUT_ROLES
    }
    pub const fn clickable() -> &'static [&'static str] {
        CLICKABLE
    }
    pub const fn short_roles() -> &'static [&'static str] {
        SHORT_ROLES
    }
    pub const fn activatable() -> &'static [&'static str] {
        ACTIVATABLE
    }
    pub const fn affirmative() -> &'static [&'static str] {
        AFFIRMATIVE
    }
    pub const fn negative() -> &'static [&'static str] {
        NEGATIVE
    }
    pub const fn file_dialogs() -> &'static [&'static str] {
        FILE_DIALOGS
    }
    pub const fn search_sites() -> &'static [&'static str] {
        SEARCH_SITES
    }
    pub const fn id_hosts() -> &'static [&'static str] {
        ID_HOSTS
    }
    pub const fn mail_apps() -> &'static [&'static str] {
        MAIL_APPS
    }
    pub const fn by_effect() -> &'static [(Effect, (&'static str, &'static str, Icon))] {
        BY_EFFECT
    }
    pub const fn reason_words() -> &'static [(Effect, (&'static str, &'static str))] {
        REASON_WORDS
    }
    pub fn allow_decision() -> Decision {
        allow()
    }
    pub fn verbs_patterns() -> Vec<(&'static str, String)> {
        VERBS_SPEC
            .iter()
            .map(|&(cat, words)| (cat.nome(), verbs_pattern(words)))
            .collect()
    }
    pub const fn topic_browser() -> &'static [(&'static str, &'static str)] {
        TOPIC_BROWSER_SPEC
    }
    pub const fn topic_app() -> &'static [(&'static str, &'static str)] {
        TOPIC_APP_SPEC
    }

    pub const REGEXES: &[(&str, &str, i64)] = &[
        ("_ADMIN_CONSOLE", ADMIN_CONSOLE_PAT, 32),
        ("_ADMIN_NAME", ADMIN_NAME_PAT, 32),
        ("_TERMINAL_NAME", TERMINAL_NAME_PAT, 32),
        ("_TERMINAL_FIELD", TERMINAL_FIELD_PAT, 32),
        ("_COMMAND_TEXT", COMMAND_TEXT_PAT, 32),
        ("_SEARCH_FIELD", SEARCH_FIELD_PAT, 32),
        ("_ADDRESS_FIELD", ADDRESS_FIELD_PAT, 32),
        ("_MAIL_HEADER", MAIL_HEADER_PAT, 32),
        ("_COMPOSER", COMPOSER_PAT, 32),
        ("_COMMENT_FIELD", COMMENT_FIELD_PAT, 32),
        ("_PASSWORD_FIELD", PASSWORD_FIELD_PAT, 32),
        ("_CARD_FIELD", CARD_FIELD_PAT, 32),
        ("_CODE_FIELD", CODE_FIELD_PAT, 32),
        ("_PUBLISH", PUBLISH_PAT, 32),
        ("_BENIGN_DELETE", BENIGN_DELETE_PAT, 32),
        ("_OVERWRITE_BUTTON", OVERWRITE_BUTTON_PAT, 32),
        ("_FORMAT_VERB", FORMAT_VERB_PAT, 32),
        ("_DRIVE", DRIVE_PAT, 32),
        ("_EXECUTABLE", EXECUTABLE_PAT, 32),
        ("_DOWNLOADED", DOWNLOADED_PAT, 32),
        ("_DOCUMENT_NAME", DOCUMENT_NAME_PAT, 32),
        ("_PAY_PAGE", PAY_PAGE_PAT, 32),
        ("_TITLE_SEPARATOR", TITLE_SEPARATOR_PAT, 32),
        ("_COUNTER", COUNTER_PAT, 32),
        ("_CHAT_SITE", CHAT_SITE_PAT, 32),
        ("_GOOGLE_HOST", GOOGLE_HOST_PAT, 32),
        ("_DOMAIN", DOMAIN_PAT, 32),
        ("_HOST", HOST_PAT, 32),
        ("_URL_BOX", URL_BOX_PAT, 32),
        ("_SCRIPT_URL", SCRIPT_URL_PAT, 34),
        ("_ASKS_SEND", ASKS_SEND_PAT, 32),
        ("_ASKS_TALK", ASKS_TALK_PAT, 32),
        ("_ASKS_PLAY", ASKS_PLAY_PAT, 32),
        ("_NO_SEND", NO_SEND_PAT, 32),
        ("_GAME", GAME_PAT, 32),
        ("_MONEY", MONEY_PAT, 32),
        ("_MAIL_SITE", MAIL_SITE_PAT, 32),
        ("_SOCIAL_SITE", SOCIAL_SITE_PAT, 32),
        ("_PUBLIC_WORD", PUBLIC_WORD_PAT, 32),
        ("_RECIPIENT", RECIPIENT_PAT, 32),
    ];

    /// Garante que todas as expressões em `LazyLock` são compiladas com sucesso.
    pub fn compilar_todas() {
        let _ = (
            &*ADMIN_CONSOLE,
            &*ADMIN_NAME,
            &*TERMINAL_NAME,
            &*TERMINAL_FIELD,
            &*COMMAND_TEXT,
            &*SEARCH_FIELD,
            &*ADDRESS_FIELD,
            &*MAIL_HEADER,
            &*COMPOSER,
            &*COMMENT_FIELD,
            &*PASSWORD_FIELD,
            &*CARD_FIELD,
            &*CODE_FIELD,
            &*VERBS,
            &*PUBLISH,
            &*BENIGN_DELETE,
            &*OVERWRITE_BUTTON,
            &*FORMAT_VERB,
            &*DRIVE,
            &*EXECUTABLE,
            &*DOWNLOADED,
            &*DOCUMENT_NAME,
            &*PAY_PAGE,
            &*TOPIC_BROWSER,
            &*TOPIC_APP,
            &*FORMAT_TITLE,
            &*TITLE_SEPARATOR,
            &*COUNTER,
            &*CHAT_SITE,
            &*GOOGLE_HOST,
            &*DOMAIN,
            &*HOST,
            &*URL_BOX,
            &*SCRIPT_URL,
            &*SCHEME_RE,
            &*PAREN_RE,
            &*YES_PREFIX_RE,
            &*OPAQUE_SPLIT_RE,
            &*REASON_RES,
            &*ASKS_SEND,
            &*ASKS_TALK,
            &*ASKS_PLAY,
            &*NO_SEND,
            &*GAME,
            &*MONEY,
            &*MAIL_SITE,
            &*SOCIAL_SITE,
            &*PUBLIC_WORD,
            &*RECIPIENT,
        );
    }
}
