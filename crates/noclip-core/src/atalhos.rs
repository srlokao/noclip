use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::contrato::{Action, Axis, Do, Place, Point, TabInfo, UIElement};
use crate::expressao::Expressao;
use crate::semelhanca;
use crate::texto;
use crate::unicode_tabela;

pub const MAX_TASK: usize = 160;
pub const MAX_QUERY: usize = 100;

pub const SITES: &[(&str, (&str, &str))] = &[
    ("youtube", ("YouTube", "https://www.youtube.com")),
    (
        "youtube music",
        ("YouTube Music", "https://music.youtube.com"),
    ),
    ("google", ("Google", "https://www.google.com")),
    ("gmail", ("Gmail", "https://mail.google.com")),
    ("google drive", ("Google Drive", "https://drive.google.com")),
    (
        "google maps",
        ("Google Maps", "https://www.google.com/maps"),
    ),
    ("maps", ("Google Maps", "https://www.google.com/maps")),
    (
        "google tradutor",
        ("Google Tradutor", "https://translate.google.com"),
    ),
    (
        "tradutor",
        ("Google Tradutor", "https://translate.google.com"),
    ),
    (
        "google agenda",
        ("Google Agenda", "https://calendar.google.com"),
    ),
    ("whatsapp", ("WhatsApp Web", "https://web.whatsapp.com")),
    ("whatsapp web", ("WhatsApp Web", "https://web.whatsapp.com")),
    ("instagram", ("Instagram", "https://www.instagram.com")),
    ("facebook", ("Facebook", "https://www.facebook.com")),
    ("twitter", ("X", "https://x.com")),
    ("linkedin", ("LinkedIn", "https://www.linkedin.com")),
    ("reddit", ("Reddit", "https://www.reddit.com")),
    ("github", ("GitHub", "https://github.com")),
    ("netflix", ("Netflix", "https://www.netflix.com")),
    ("twitch", ("Twitch", "https://www.twitch.tv")),
    ("spotify", ("Spotify", "https://open.spotify.com")),
    ("discord", ("Discord", "https://discord.com/app")),
    ("outlook", ("Outlook", "https://outlook.live.com")),
    ("chatgpt", ("ChatGPT", "https://chatgpt.com")),
    ("claude", ("Claude", "https://claude.ai")),
    ("gemini", ("Gemini", "https://gemini.google.com")),
    (
        "mercado livre",
        ("Mercado Livre", "https://www.mercadolivre.com.br"),
    ),
    (
        "mercadolivre",
        ("Mercado Livre", "https://www.mercadolivre.com.br"),
    ),
    ("amazon", ("Amazon", "https://www.amazon.com.br")),
    ("shopee", ("Shopee", "https://shopee.com.br")),
];

pub const SEARCH: &[(&str, (&str, &str))] = &[
    (
        "google",
        ("no Google", "https://www.google.com/search?q={}"),
    ),
    (
        "youtube",
        (
            "no YouTube",
            "https://www.youtube.com/results?search_query={}",
        ),
    ),
    (
        "youtube music",
        ("no YouTube Music", "https://music.youtube.com/search?q={}"),
    ),
    (
        "mercado livre",
        (
            "no Mercado Livre",
            "https://lista.mercadolivre.com.br/{path}",
        ),
    ),
    (
        "mercadolivre",
        (
            "no Mercado Livre",
            "https://lista.mercadolivre.com.br/{path}",
        ),
    ),
    ("amazon", ("na Amazon", "https://www.amazon.com.br/s?k={}")),
    (
        "shopee",
        ("na Shopee", "https://shopee.com.br/search?keyword={}"),
    ),
    (
        "magalu",
        (
            "no Magalu",
            "https://www.magazineluiza.com.br/busca/{path}/",
        ),
    ),
    (
        "magazine luiza",
        (
            "no Magalu",
            "https://www.magazineluiza.com.br/busca/{path}/",
        ),
    ),
    ("olx", ("na OLX", "https://www.olx.com.br/brasil?q={}")),
    (
        "aliexpress",
        (
            "no AliExpress",
            "https://pt.aliexpress.com/wholesale?SearchText={}",
        ),
    ),
    (
        "wikipedia",
        (
            "na Wikipédia",
            "https://pt.wikipedia.org/w/index.php?search={}",
        ),
    ),
    ("bing", ("no Bing", "https://www.bing.com/search?q={}")),
    (
        "duckduckgo",
        ("no DuckDuckGo", "https://duckduckgo.com/?q={}"),
    ),
    ("github", ("no GitHub", "https://github.com/search?q={}")),
    (
        "spotify",
        ("no Spotify", "https://open.spotify.com/search/{path}"),
    ),
    (
        "google maps",
        (
            "no Google Maps",
            "https://www.google.com/maps/search/{path}",
        ),
    ),
    (
        "maps",
        (
            "no Google Maps",
            "https://www.google.com/maps/search/{path}",
        ),
    ),
    (
        "netflix",
        ("na Netflix", "https://www.netflix.com/search?q={}"),
    ),
    (
        "reddit",
        ("no Reddit", "https://www.reddit.com/search/?q={}"),
    ),
];

pub const WEB_FIRST: &[&str] = &["google", "youtube"];

pub const ALIASES: &[(&str, &str)] = &[
    ("vs code", "visual studio code"),
    ("vscode", "visual studio code"),
    ("chrome", "google chrome"),
    ("edge", "microsoft edge"),
    ("explorador", "explorador de arquivos"),
    ("notepad", "bloco de notas"),
    ("zap", "whatsapp"),
    ("wpp", "whatsapp"),
    ("insta", "instagram"),
];

pub const SEARCH_VERB: &str =
    r"(?:pesquisa|pesquise|pesquisar|procura|procure|procurar|busca|busque|buscar)";

pub const CHAINED_PATTERN: &str = concat!(
    r"\b(?:depois|em seguida|e entao|logo apos)\b|(?:\be|,|;) (?:(?:me|tambem) )?(?:abre|abra|abrir|manda|mande",
    r"|envia|envie|clica|clique|toca|toque|entra|entre|coloca|coloque|poe|ponha|adiciona|adicione|compra|compre",
    r"|salva|salve|baixa|baixe|fecha|feche|copia|copie|cola|cole|escreve|escreva|digita|digite|responde",
    r"|responda|instala|instale|apaga|apague|exclui|exclua|posta|poste|publica|publique|compartilha",
    r"|compartilhe|reproduz|reproduza|assiste|assista|mostra|mostre|seleciona|selecione|pesquisa|pesquise",
    r"|procura|procure|busca|busque|liga|ligue|paga|pague|bota|bote|escolhe|escolha|curte|curta|deixa|deixe",
    r"|da play|da (?:um )?like|me)\b"
);

pub const COMPOUND_PATTERN: &str = r" e |[,;]";

pub const OPEN_PATTERN: &str = concat!(
    r"(?:abre|abra|abrir|entra|entre|entrar|acessa|acesse|acessar) (?:(?:o|a|no|na|em) )?",
    r"(?:(?:app|aplicativo|programa|site|pagina|link) (?:(?:do|da|de) )?)?(?P<target>.+?)",
    r"(?:(?: e |, )(?:pesquisa|pesquise|pesquisar|procura|procure|procurar|busca|busque|buscar) (?:por )?(?P<q>.+))?"
);

pub const GO_PATTERN: &str = concat!(
    r"(?:vai|va|ir|muda|mude|troca|troque|alterna|alterne|volta|volte) (?:pra|para|pro|no) (?:(?:a|o) )?",
    r"(?P<window>janela (?:(?:do|da|de) )?)?(?P<target>.+)"
);

pub const TAB_MOVE: &str =
    r"(?:(?:vai|va|muda|mude|troca|troque|passa|volta|volte) (?:pra|para) (?:a )?)?";

pub const KEYBOARD_PHRASES_DEF: &[(&str, &str, &str)] = &[
    (
        concat!(
            r"(?:(?:vai|va|muda|mude|troca|troque|passa|volta|volte) (?:pra|para) (?:a )?)?",
            "proxima aba"
        ),
        "ctrl+tab",
        "Indo para a próxima aba",
    ),
    (
        concat!(
            r"(?:(?:vai|va|muda|mude|troca|troque|passa|volta|volte) (?:pra|para) (?:a )?)?",
            "aba anterior"
        ),
        "ctrl+shift+tab",
        "Voltando para a aba anterior",
    ),
    (
        r"(?:abre|abra|abrir|mostra|mostre) (?:a )?(?:busca|pesquisa) (?:na|da|nesta) pagina",
        "ctrl+f",
        "Abrindo a busca na página",
    ),
    (
        r"(?:avanca|avance|avancar) (?:uma |a )?pagina",
        "alt+right",
        "Avançando uma página",
    ),
    (
        r"(?:vai|va|volta|volte|rola|role) (?:para |pra )?(?:o |ao |pro )?(?:topo|inicio) da pagina",
        "ctrl+home",
        "Indo ao início da página",
    ),
    (
        r"(?:vai|va|rola|role) (?:para |pra )?(?:o |ao |pro )?(?:fim|final) da pagina",
        "ctrl+end",
        "Indo ao fim da página",
    ),
    (
        r"(?:fecha|feche|fechar) (?:(?:a|essa|esta) )?aba(?: atual)?",
        "ctrl+w",
        "Fechando a aba",
    ),
    (
        r"(?:(?:abre|abra|abrir) )?(?:uma )?nova aba|(?:abre|abra|abrir) (?:uma )?aba(?: nova)?",
        "ctrl+t",
        "Abrindo uma nova aba",
    ),
    (
        r"(?:reabre|reabra|reabrir) (?:a )?aba(?: fechada)?",
        "ctrl+shift+t",
        "Reabrindo a aba fechada",
    ),
    (
        r"(?:volta|volte|voltar)(?: (?:a|uma) pagina)?|pagina anterior",
        "alt+left",
        "Voltando uma página",
    ),
    (
        r"(?:atualiza|atualize|atualizar|recarrega|recarregue|recarregar) (?:a|essa|esta) pagina",
        "ctrl+r",
        "Atualizando a página",
    ),
];

pub const COUNT_WORDS: &[(&str, usize)] = &[
    ("um", 1),
    ("uma", 1),
    ("dois", 2),
    ("duas", 2),
    ("tres", 3),
    ("quatro", 4),
    ("cinco", 5),
    ("seis", 6),
    ("sete", 7),
    ("oito", 8),
    ("nove", 9),
    ("dez", 10),
    ("onze", 11),
    ("doze", 12),
    ("treze", 13),
    ("quatorze", 14),
    ("catorze", 14),
    ("quinze", 15),
    ("dezesseis", 16),
    ("dezessete", 17),
    ("dezoito", 18),
    ("dezenove", 19),
    ("vinte", 20),
];

pub const SCROLL_PATTERN: &str = concat!(
    r"(?:rola|role|rolar)(?: (?:a )?(?:pagina|tela))?(?: (?:pra|para))? (?P<dir>baixo|cima)",
    r"|(?P<down>desce|desca|descer)(?: (?:a )?(?:pagina|tela))",
    r"|(?P<up>sobe|suba|subir)(?: (?:a )?(?:pagina|tela))"
);

pub const URL_PATTERN: &str = concat!(
    r"(?:https?://)?(?:[a-z0-9-]+\.)+(?:com|net|org|br|io|dev|app|gov|edu|co|me|tv|gg|ai|info|xyz|pt|uk|us|de|fr",
    r"|es|it|ar|mx|site|online|store|blog)(?::\d{1,5})?(?:[/?#]\S*)?"
);

pub const PREFIX_PATTERN: &str = r"^(?:(?:ei|oi|ola),? )?(?:noclip[,:]? )?(?:por favor,? )?(?:(?:voce )?(?:pode|consegue) )?(?:me )?";
pub const SUFFIX_PATTERN: &str = r"(?:,? (?:por favor|pfv|pra mim|para mim|aí))+$";

pub const TAB_TITLE_PATTERN: &str = concat!(
    r"(?:vai|va|muda|mude|troca|troque|alterna|alterne|volta|volte) (?:para a|pra a|pra|para|na) ",
    r"aba (?:(?:do|da|de) )?(.+)"
);

pub const CLICK_LABEL_PATTERN: &str = concat!(
    r"(?:clicar?|clique|aperta|aperte|pressiona|pressione) (?:no |na |em |o |a )?",
    r"(?:(botao|link) )?(.+)"
);

pub const SEARCH_WORDS: &[&str] = &["buscar", "busca", "pesquisa", "pesquisar", "search"];

pub const SEARCH_FORM_PATTERN: &str = concat!(
    r#"(?:digite|digita|escreva|escreve) ["“]([^"”]{1,80})["”] no campo de (?:busca|pesquisa)"#,
    r#" e (?:clica|clique) (?:em|no) (?:botao )?["“]?(buscar|pesquisar|search)["”]?"#
);

pub fn site_name_pattern() -> String {
    let mut keys: Vec<&str> = SEARCH.iter().map(|&(k, _)| k).collect();
    keys.sort_by_key(|a| std::cmp::Reverse(a.chars().count()));
    format!("(?P<site>{})", keys.join("|"))
}

pub fn search_site_last_pattern() -> String {
    format!(
        "{SEARCH_VERB} (?:por )?(?P<q>.+?) (?:no|na|em) {}",
        site_name_pattern()
    )
}

pub fn search_site_first_pattern() -> String {
    format!(
        "{SEARCH_VERB} (?:no|na|em) {} (?:por )?(?P<q>.+)",
        site_name_pattern()
    )
}

pub fn ends_with_site_pattern() -> String {
    format!(" (?:no|na|em) {}$", site_name_pattern())
}

pub fn multi_new_tab_pattern() -> String {
    let mut keys: Vec<&str> = COUNT_WORDS.iter().map(|&(k, _)| k).collect();
    keys.sort_by_key(|a| std::cmp::Reverse(a.chars().count()));
    format!(
        r"(?:(?:abre|abra|abrir|cria|crie|criar) )?(?:mais )?(?P<n>\d{{1,2}}|{}) (?:novas? )?(?:abas?|guias?)(?: novas?)?",
        keys.join("|")
    )
}

#[allow(clippy::expect_used)]
fn fullmatch_regex(pattern: &str) -> Regex {
    Regex::new(&format!(r"\A(?:{pattern})\z")).expect("expressão fullmatch")
}

#[allow(clippy::expect_used)]
static SEARCH_SITE_LAST: LazyLock<Regex> =
    LazyLock::new(|| fullmatch_regex(&search_site_last_pattern()));

#[allow(clippy::expect_used)]
static SEARCH_SITE_FIRST: LazyLock<Regex> =
    LazyLock::new(|| fullmatch_regex(&search_site_first_pattern()));

#[allow(clippy::expect_used)]
static ENDS_WITH_SITE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(" (?:no|na|em) {}\\z", site_name_pattern()))
        .expect("expressão _ENDS_WITH_SITE")
});

#[allow(clippy::expect_used)]
static CHAINED: LazyLock<Expressao> =
    LazyLock::new(|| Expressao::nova(CHAINED_PATTERN).expect("expressão _CHAINED"));

#[allow(clippy::expect_used)]
static COMPOUND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("(?i){COMPOUND_PATTERN}")).expect("expressão _COMPOUND"));

#[allow(clippy::expect_used)]
static OPEN: LazyLock<Regex> = LazyLock::new(|| fullmatch_regex(OPEN_PATTERN));

#[allow(clippy::expect_used)]
static GO: LazyLock<Regex> = LazyLock::new(|| fullmatch_regex(GO_PATTERN));

#[allow(clippy::expect_used)]
static KEYBOARD_PHRASES: LazyLock<Vec<(Regex, &'static str, &'static str)>> = LazyLock::new(|| {
    KEYBOARD_PHRASES_DEF
        .iter()
        .map(|&(pat, keys, reason)| (fullmatch_regex(pat), keys, reason))
        .collect()
});

#[allow(clippy::expect_used)]
static MULTI_NEW_TAB: LazyLock<Regex> = LazyLock::new(|| fullmatch_regex(&multi_new_tab_pattern()));

#[allow(clippy::expect_used)]
static TAB_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| fullmatch_regex(&format!(r"{TAB_MOVE}aba (?:numero )?([1-8])")));

#[allow(clippy::expect_used)]
static LAST_TAB: LazyLock<Regex> =
    LazyLock::new(|| fullmatch_regex(&format!("{TAB_MOVE}ultima aba")));

#[allow(clippy::expect_used)]
static SCROLL: LazyLock<Regex> = LazyLock::new(|| fullmatch_regex(SCROLL_PATTERN));

#[allow(clippy::expect_used)]
static URL: LazyLock<Regex> = LazyLock::new(|| fullmatch_regex(&format!("(?i){URL_PATTERN}")));

#[allow(clippy::expect_used)]
static PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(PREFIX_PATTERN).expect("expressão _PREFIX"));

#[allow(clippy::expect_used)]
static SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("(?i){SUFFIX_PATTERN}")).expect("expressão _SUFFIX"));

#[allow(clippy::expect_used)]
static NEGATIVE_OR_CONDITIONAL: LazyLock<Expressao> = LazyLock::new(|| {
    Expressao::nova(r"\b(?:nao|nunca|sem|exceto|se|ou|quando|caso)\b")
        .expect("expressão de recusa em resolve")
});

#[allow(clippy::expect_used)]
static CHAIN_SEP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" e (?:depois )?").expect("expressão de separador"));

#[allow(clippy::expect_used)]
static TAB_TITLE: LazyLock<Regex> = LazyLock::new(|| fullmatch_regex(TAB_TITLE_PATTERN));

#[allow(clippy::expect_used)]
static CLICK_LABEL: LazyLock<Regex> = LazyLock::new(|| fullmatch_regex(CLICK_LABEL_PATTERN));

#[allow(clippy::expect_used)]
static SEARCH_FORM: LazyLock<Regex> = LazyLock::new(|| fullmatch_regex(SEARCH_FORM_PATTERN));

#[allow(clippy::expect_used)]
static SEARCH_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    fullmatch_regex(concat!(
        r"(.+?) e (?:depois )?(?:toca|toque|reproduz|reproduza|coloca|coloque|bota|bote|poe|da play|de play|clica|clique|abre|abra|mostra|mostre|",
        r"compara|compare|resume|resuma|me diz|me diga|escolhe|escolha|seleciona|selecione) .+"
    ))
});

/// Tipo do controle em um pedido de clique.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    Any,
    Button,
    Link,
}

/// Pedido completo que pode ser resolvido com a lista de abas ou controles visíveis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetRequest {
    Tab { title: String },
    Click { label: String, kind: ControlKind },
    Search { button: String, query: String },
}

/// Inícios dos 68 blocos de dígitos decimais (`Nd`) no Unicode 15.0 (Python 3.12).
const ND_ZEROS: &[u32] = &[
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60,
    0x16AC0, 0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0,
    0x1E950, 0x1FBF0,
];

fn unicode_decimal_digit(ch: char) -> Option<usize> {
    let cp = ch as u32;
    if ch.is_ascii_digit() {
        return Some((cp - 0x30) as usize);
    }
    let idx = ND_ZEROS.partition_point(|&base| base <= cp);
    if idx == 0 {
        return None;
    }
    let base = ND_ZEROS[idx - 1];
    let offset = cp - base;
    if offset < 10 {
        Some(offset as usize)
    } else {
        None
    }
}

fn parse_unicode_uint(s: &str) -> Option<usize> {
    if s.is_empty() {
        return None;
    }
    let mut acc = 0usize;
    for ch in s.chars() {
        let d = unicode_decimal_digit(ch)?;
        acc = acc.checked_mul(10)?.checked_add(d)?;
    }
    Some(acc)
}

fn is_python_isdigit(s: &str) -> bool {
    !s.is_empty() && s.chars().all(unicode_tabela::is_digit)
}

pub(crate) fn split_python_whitespace(s: &str) -> impl Iterator<Item = &str> {
    s.split(unicode_tabela::is_space)
        .filter(|part| !part.is_empty())
}

fn join_python_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, part) in split_python_whitespace(s).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

fn strip_python_whitespace(s: &str) -> &str {
    s.trim_matches(unicode_tabela::is_space)
}

pub(crate) fn nth_char_byte_offset(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(idx, _)| idx)
}

pub(crate) fn slice_by_fold_bytes<'a>(
    original: &'a str,
    folded: &str,
    fold_start: usize,
    fold_end: usize,
) -> &'a str {
    let char_start = folded[..fold_start].chars().count();
    let char_len = folded[fold_start..fold_end].chars().count();
    let orig_start = nth_char_byte_offset(original, char_start);
    let orig_end = orig_start + nth_char_byte_offset(&original[orig_start..], char_len);
    &original[orig_start..orig_end]
}

fn lookup_alias(key: &str) -> &str {
    ALIASES
        .iter()
        .find(|&&(k, _)| k == key)
        .map_or(key, |&(_, v)| v)
}

fn lookup_site(key: &str) -> Option<(&'static str, &'static str)> {
    SITES.iter().find(|&&(k, _)| k == key).map(|&(_, v)| v)
}

fn lookup_search(key: &str) -> Option<(&'static str, &'static str)> {
    SEARCH.iter().find(|&&(k, _)| k == key).map(|&(_, v)| v)
}

fn unbranded(key: &str) -> &str {
    key.strip_prefix("microsoft ")
        .or_else(|| key.strip_prefix("google "))
        .unwrap_or(key)
}

fn key_fast(name: &str) -> String {
    if name.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        let mut out = String::with_capacity(name.len());
        let mut em_palavra = false;
        let mut precisa_espaco = false;
        for b in name.bytes() {
            if b == b' ' {
                if em_palavra {
                    precisa_espaco = true;
                    em_palavra = false;
                }
            } else {
                if precisa_espaco {
                    out.push(' ');
                    precisa_espaco = false;
                }
                out.push(b.to_ascii_lowercase() as char);
                em_palavra = true;
            }
        }
        return out;
    }
    texto::key_atalhos(name)
}

fn find_app(target: &str, apps: &[String]) -> Option<String> {
    let mut raw_keys: Vec<(String, &str)> = Vec::with_capacity(apps.len());
    let mut entries: Vec<(String, &str)> = Vec::with_capacity(apps.len());
    let mut index: HashMap<String, usize> = HashMap::with_capacity(apps.len());

    for name in apps {
        let key = key_fast(name);
        if let Some(&pos) = index.get(&key) {
            entries[pos].1 = name.as_str();
        } else {
            let pos = entries.len();
            index.insert(key.clone(), pos);
            entries.push((key.clone(), name.as_str()));
        }
        raw_keys.push((key, name.as_str()));
    }
    for (key, name) in &raw_keys {
        if let Some(unb) = key
            .strip_prefix("microsoft ")
            .or_else(|| key.strip_prefix("google "))
            && !index.contains_key(unb)
        {
            let pos = entries.len();
            let unb_key = unb.to_owned();
            index.insert(unb_key.clone(), pos);
            entries.push((unb_key, *name));
        }
    }

    let wanted_raw = key_fast(target);
    let aliased = lookup_alias(&wanted_raw);
    let exact = index
        .get(&wanted_raw)
        .map(|&pos| entries[pos].1)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            index
                .get(aliased)
                .map(|&pos| entries[pos].1)
                .filter(|s| !s.is_empty())
        });
    if let Some(found) = exact {
        return Some(found.to_owned());
    }

    let wanted = aliased;
    let wanted_len = wanted.chars().count();
    if wanted_len < 4 || wanted.contains('.') || lookup_site(wanted).is_some() {
        return None;
    }

    let wanted_first = wanted.chars().next();
    let word_count = split_python_whitespace(wanted).count();
    let mut scored: Vec<(f64, &str)> = Vec::new();
    for (cand, orig) in &entries {
        if cand.is_empty()
            || cand.chars().next() != wanted_first
            || split_python_whitespace(cand).count() != word_count
            || cand.chars().count().abs_diff(wanted_len) > 1
        {
            continue;
        }
        let ratio = semelhanca::ratio(wanted, cand);
        if ratio >= 0.80 {
            scored.push((ratio, *orig));
        }
    }
    if scored.is_empty() {
        return None;
    }
    // sort_by em Rust é estável, igual ao Timsort do Python.
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (best_ratio, best_app) = scored[0];
    if let Some(&(other_ratio, _)) = scored[1..].iter().find(|&&(_, orig)| orig != best_app)
        && best_ratio - other_ratio < 0.12
    {
        return None;
    }
    Some(best_app.to_owned())
}

fn app_window(app: &str, windows: &[(u32, String)]) -> Option<u32> {
    let key = texto::key_atalhos(app);
    let unb = unbranded(&key);
    let premium = format!("{key} premium");
    let free = format!("{key} free");
    for (window_id, title) in windows {
        let parts = texto::segments(title);
        if let Some(last) = parts.last()
            && (last == &key || last == unb)
        {
            return Some(*window_id);
        }
        if parts.len() == 1 && (parts[0] == premium || parts[0] == free) {
            return Some(*window_id);
        }
    }
    None
}

fn contains_whole_word(haystack: &str, word: &str) -> bool {
    if word.is_empty() {
        return true;
    }
    let mut offset = 0usize;
    while let Some(rel) = haystack[offset..].find(word) {
        let start = offset + rel;
        let end = start + word.len();
        let before_ok = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !unicode_tabela::is_word_char(c));
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !unicode_tabela::is_word_char(c));
        if before_ok && after_ok {
            return true;
        }
        match haystack[start..].chars().next() {
            Some(ch) => offset = start + ch.len_utf8(),
            None => break,
        }
    }
    false
}

fn named_window(target: &str, windows: &[(u32, String)]) -> Option<u32> {
    let key = texto::key_atalhos(target);
    let aliased = lookup_alias(&key);
    let words: Vec<&str> = split_python_whitespace(aliased).collect();
    if words.is_empty() {
        return None;
    }
    let mut first_id: Option<u32> = None;
    let mut first_app: Option<String> = None;
    for (window_id, title) in windows {
        let title_key = texto::key_atalhos(title);
        if words.iter().all(|w| contains_whole_word(&title_key, w)) {
            let app = texto::segments(title).pop().unwrap_or_default();
            match (&first_id, &first_app) {
                (None, _) => {
                    first_id = Some(*window_id);
                    first_app = Some(app);
                }
                (Some(_), Some(prev_app)) if *prev_app != app => {
                    return None;
                }
                _ => {}
            }
        }
    }
    first_id
}

fn hotkey(keys: &str, reason: impl Into<String>) -> Vec<Action> {
    vec![Action::new(Do::Hotkey(keys.to_owned()), reason)]
}

fn open_url(url: String, reason: impl Into<String>) -> Vec<Action> {
    vec![Action::new(Do::OpenUrl(url), reason)]
}

fn focus(window_id: u32, reason: impl Into<String>) -> Vec<Action> {
    vec![Action::new(Do::FocusWindow(window_id), reason)]
}

fn is_url_safe(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b'~')
}

fn percent_encode(s: &str, space_as_plus: bool) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if space_as_plus && b == b' ' {
            out.push('+');
        } else if is_url_safe(b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

fn search(site: &str, query: &str) -> Option<Vec<Action>> {
    let query = query.trim_matches([
        ' ', '"', '\'', '\u{201C}', '\u{201D}', '\u{2018}', '\u{2019}',
    ]);
    let query_len = query.chars().count();
    if query.is_empty() || query_len > MAX_QUERY || CHAINED.is_match(&texto::fold_atalhos(query)) {
        return None;
    }
    let (where_label, template) = lookup_search(site)?;
    let url = if template.contains("{path}") {
        let words = if template.contains("mercadolivre") {
            split_python_whitespace(query).collect::<Vec<_>>().join("-")
        } else {
            query.to_owned()
        };
        template.replace("{path}", &percent_encode(&words, false))
    } else {
        template.replace("{}", &percent_encode(query, true))
    };
    let shown = if query_len <= 40 {
        query.to_owned()
    } else {
        let mut s: String = query.chars().take(39).collect();
        s.push('…');
        s
    };
    Some(open_url(url, format!("Pesquisando {shown} {where_label}")))
}

struct LazyCellOnce<T, F> {
    init: Cell<Option<F>>,
    value: OnceCell<T>,
}

impl<T: Default, F: FnOnce() -> T> LazyCellOnce<T, F> {
    fn new(f: F) -> Self {
        Self {
            init: Cell::new(Some(f)),
            value: OnceCell::new(),
        }
    }

    fn get(&self) -> &T {
        self.value
            .get_or_init(|| self.init.take().map(|f| f()).unwrap_or_default())
    }
}

fn strip_http_scheme(url: &str) -> &str {
    if url
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
    {
        &url[7..]
    } else if url
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        &url[8..]
    } else {
        url
    }
}

fn has_http_scheme(url: &str) -> bool {
    url.get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || url
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

fn open<FA, FW>(
    target: &str,
    apps: &LazyCellOnce<Vec<String>, FA>,
    windows: &LazyCellOnce<Vec<(u32, String)>, FW>,
) -> Option<Vec<Action>>
where
    FA: FnOnce() -> Vec<String>,
    FW: FnOnce() -> Vec<(u32, String)>,
{
    if let Some(app) = find_app(target, apps.get()) {
        if let Some(window_id) = app_window(&app, windows.get()) {
            return Some(focus(window_id, format!("Indo para {app}")));
        }
        return Some(vec![Action::new(
            Do::OpenApp(app.clone()),
            format!("Abrindo {app}"),
        )]);
    }
    let key = texto::key_atalhos(target);
    if let Some((label, url)) = lookup_site(lookup_alias(&key)) {
        return Some(open_url(url.to_owned(), format!("Abrindo {label}")));
    }
    if URL.is_match(target) && !target.contains('\\') && !target.contains('@') {
        let url = if has_http_scheme(target) {
            target.to_owned()
        } else {
            format!("https://{target}")
        };
        let host = strip_http_scheme(&url).split('/').next().unwrap_or("");
        return Some(open_url(url.clone(), format!("Abrindo {host}")));
    }
    None
}

pub(crate) fn phrase(task: &str) -> (String, String) {
    let nfc = texto::nfc(task);
    let joined = join_python_whitespace(&nfc);
    let original = joined.trim_end_matches([' ', '.', '!', '?']);
    if original.is_empty() || original.chars().count() > MAX_TASK {
        return (String::new(), String::new());
    }
    let folded = texto::fold_atalhos(original);
    let fold_start = PREFIX.find(&folded).map_or(0, |m| m.end());
    let char_start = folded[..fold_start].chars().count();
    let orig_start = nth_char_byte_offset(original, char_start);

    let orig_end = match SUFFIX.find(&original[orig_start..]) {
        Some(m) => orig_start + m.start(),
        None => original.len(),
    };
    let char_len = original[orig_start..orig_end].chars().count();
    let fold_end = fold_start + nth_char_byte_offset(&folded[fold_start..], char_len);
    (
        original[orig_start..orig_end].to_owned(),
        folded[fold_start..fold_end].to_owned(),
    )
}

fn resolve_single<FA, FW>(
    original: &str,
    folded: &str,
    apps: &LazyCellOnce<Vec<String>, FA>,
    windows: &LazyCellOnce<Vec<(u32, String)>, FW>,
) -> Option<Vec<Action>>
where
    FA: FnOnce() -> Vec<String>,
    FW: FnOnce() -> Vec<(u32, String)>,
{
    let part = |m: regex::Match<'_>| {
        strip_python_whitespace(slice_by_fold_bytes(original, folded, m.start(), m.end()))
    };

    for (pattern, keys, reason) in KEYBOARD_PHRASES.iter() {
        if pattern.is_match(folded) {
            return Some(hotkey(keys, *reason));
        }
    }

    if let Some(caps) = MULTI_NEW_TAB.captures(folded)
        && let Some(raw_n) = caps.name("n").map(|m| m.as_str())
    {
        let n = parse_unicode_uint(raw_n).or_else(|| {
            COUNT_WORDS
                .iter()
                .find(|&&(k, _)| k == raw_n)
                .map(|&(_, v)| v)
        })?;
        if !(1..=20).contains(&n) {
            return None;
        }
        if n == 1 {
            return Some(hotkey("ctrl+t", "Abrindo uma nova aba"));
        }
        let reason = format!("Abrindo {n} novas abas");
        return Some(
            (0..n)
                .map(|_| Action::new(Do::Hotkey("ctrl+t".to_owned()), reason.clone()))
                .collect(),
        );
    }

    if let Some(caps) = TAB_NUMBER.captures(folded)
        && let Some(n) = caps.get(1).map(|m| m.as_str())
    {
        return Some(hotkey(&format!("ctrl+{n}"), format!("Indo para a aba {n}")));
    }

    if LAST_TAB.is_match(folded) {
        return Some(hotkey("ctrl+9", "Indo para a última aba"));
    }

    if let Some(caps) = SCROLL.captures(folded) {
        let down =
            caps.name("down").is_some() || caps.name("dir").map(|m| m.as_str()) == Some("baixo");
        let reason = if down {
            "Rolando para baixo"
        } else {
            "Rolando para cima"
        };
        return Some(vec![Action::new(
            Do::Scroll {
                at: Point { x: 500, y: 500 },
                amount: if down { -3 } else { 3 },
                axis: Axis::Vertical,
            },
            reason,
        )]);
    }

    let last = SEARCH_SITE_LAST.captures(folded);
    let first = SEARCH_SITE_FIRST.captures(folded);
    if last.is_some() && first.is_some() {
        return None;
    }
    let is_first = first.is_some();
    if let Some(caps) = first.or(last) {
        let q_match = caps.name("q")?;
        let site_match = caps.name("site")?;
        let query = part(q_match);
        if is_first && COMPOUND.is_match(query) {
            return None;
        }
        return search(site_match.as_str(), query);
    }

    if let Some(caps) = GO.captures(folded) {
        let target_str = part(caps.name("target")?);
        let target_key = texto::key_atalhos(target_str);
        if target_key.starts_with("aba ") {
            return None;
        }
        if let Some(window_id) = named_window(target_str, windows.get()) {
            return Some(focus(
                window_id,
                format!("Indo para a janela do {target_str}"),
            ));
        }
        if caps.name("window").is_some() {
            return None;
        }
        if lookup_site(lookup_alias(&target_key)).is_some() {
            return open(target_str, apps, windows);
        }
        return None;
    }

    if let Some(caps) = OPEN.captures(folded) {
        let target_str = part(caps.name("target")?);
        let Some(q_match) = caps.name("q") else {
            return open(target_str, apps, windows);
        };
        let target_key = texto::key_atalhos(target_str);
        let site = lookup_alias(&target_key);
        if lookup_search(site).is_none()
            || (!WEB_FIRST.contains(&site) && find_app(target_str, apps.get()).is_some())
        {
            return None;
        }
        let query = part(q_match);
        if COMPOUND.is_match(query) || ENDS_WITH_SITE.is_match(q_match.as_str()) {
            return None;
        }
        return search(site, query);
    }

    None
}

/// Resolve um pedido localmente sem IA, consultando `apps` e `windows` no máximo uma vez e só se necessário.
pub fn resolve(
    task: &str,
    apps: impl FnOnce() -> Vec<String>,
    windows: impl FnOnce() -> Vec<(u32, String)>,
) -> Option<Vec<Action>> {
    let (original, folded) = phrase(task);
    if original.is_empty() {
        return None;
    }

    let apps_cell = LazyCellOnce::new(apps);
    let windows_cell = LazyCellOnce::new(windows);

    if let Some(single) = resolve_single(&original, &folded, &apps_cell, &windows_cell) {
        return Some(single);
    }

    if let Some(open_caps) = OPEN.captures(&folded)
        && open_caps.name("q").is_some()
    {
        return None;
    }

    if NEGATIVE_OR_CONDITIONAL.is_match(&folded) {
        return None;
    }

    let seps: Vec<(usize, usize)> = CHAIN_SEP
        .find_iter(&folded)
        .map(|m| (m.start(), m.end()))
        .collect();
    if !(1..=2).contains(&seps.len()) {
        return None;
    }

    let mut bounds: Vec<usize> = Vec::with_capacity(seps.len() * 2 + 2);
    bounds.push(0);
    for (s, e) in seps {
        bounds.push(s);
        bounds.push(e);
    }
    bounds.push(folded.len());

    let mut combined: Vec<Action> = Vec::new();
    for &[s, e] in bounds.as_chunks::<2>().0 {
        let orig_part =
            slice_by_fold_bytes(&original, &folded, s, e).trim_matches([' ', '.', '!', '?']);
        let fold_part = folded[s..e].trim_matches([' ', '.', '!', '?']);
        if orig_part.is_empty() || fold_part.is_empty() {
            return None;
        }
        let part_actions = resolve_single(orig_part, fold_part, &apps_cell, &windows_cell)?;
        if part_actions.is_empty() {
            return None;
        }
        combined.extend(part_actions);
        if combined.len() > 25 {
            return None;
        }
    }

    Some(combined)
}

/// Pedido completo que pode ser resolvido com a lista de abas ou os controles visíveis.
pub fn target(task: &str) -> Option<TargetRequest> {
    let (original, folded) = phrase(task);
    if let Some(caps) = SEARCH_FORM.captures(&folded) {
        let q_match = caps.get(1)?;
        let btn_match = caps.get(2)?;
        let query = slice_by_fold_bytes(&original, &folded, q_match.start(), q_match.end());
        return Some(TargetRequest::Search {
            button: btn_match.as_str().to_owned(),
            query: query.to_owned(),
        });
    }
    if CHAINED.is_match(&folded) || COMPOUND.is_match(&folded) {
        return None;
    }
    if let Some(caps) = TAB_TITLE.captures(&folded) {
        let title = caps
            .get(1)?
            .as_str()
            .trim_matches(['"', '\u{201C}', '\u{201D}']);
        if title.chars().count() >= 2 && !is_python_isdigit(title) {
            return Some(TargetRequest::Tab {
                title: title.to_owned(),
            });
        }
    }
    if let Some(caps) = CLICK_LABEL.captures(&folded) {
        let label = caps
            .get(2)?
            .as_str()
            .trim_matches(['"', '\u{201C}', '\u{201D}']);
        if !matches!(
            label,
            "botao" | "link" | "ali" | "aqui" | "isso" | "nele" | "nela"
        ) && label.chars().count() >= 2
        {
            let kind = match caps.get(1).map(|m| m.as_str()) {
                Some("botao") => ControlKind::Button,
                Some("link") => ControlKind::Link,
                _ => ControlKind::Any,
            };
            return Some(TargetRequest::Click {
                label: label.to_owned(),
                kind,
            });
        }
    }
    None
}

/// Escolhe a aba única que casa com `title`.
pub fn tab_step(title: &str, tabs: &[TabInfo]) -> Option<Action> {
    let mut hit: Option<&TabInfo> = None;
    for tab in tabs {
        if title == texto::key_atalhos(&tab.title)
            || texto::segments(&tab.title).iter().any(|seg| seg == title)
        {
            if hit.is_some() {
                return None;
            }
            hit = Some(tab);
        }
    }
    let tab = hit?;
    Some(Action::new(
        Do::SwitchTab(tab.id),
        "Indo para a aba solicitada",
    ))
}

/// Resolve um pedido de clique ou busca sobre os controles visíveis.
pub fn control_steps(request: &TargetRequest, elements: &[UIElement]) -> Option<Vec<Action>> {
    let (label, roles, search_query): (&str, &[&str], Option<&str>) = match request {
        TargetRequest::Tab { .. } => return None,
        TargetRequest::Click { label, kind } => {
            let roles: &[&str] = match kind {
                ControlKind::Button => &["Button"],
                ControlKind::Link => &["Hyperlink"],
                ControlKind::Any => &["Button", "Hyperlink"],
            };
            (label.as_str(), roles, None)
        }
        TargetRequest::Search { button, query } => (button.as_str(), &["Button"], Some(query)),
    };

    let mut hit: Option<&UIElement> = None;
    for el in elements {
        if roles.contains(&el.role.as_str()) && texto::key_atalhos(&el.name) == label {
            if hit.is_some() {
                return None;
            }
            hit = Some(el);
        }
    }
    let hit = hit?;
    let click = Action::new(
        Do::Click(Place::Element(hit.element_id)),
        format!("Clicando em {}", hit.name),
    );

    let Some(query) = search_query else {
        return Some(vec![click]);
    };

    let mut field: Option<&UIElement> = None;
    for el in elements {
        if el.role == "Edit" && SEARCH_WORDS.contains(&texto::key_atalhos(&el.name).as_str()) {
            if field.is_some() {
                return None;
            }
            field = Some(el);
        }
    }
    let field = field?;
    if field.runtime_id.is_empty() || field.readonly() || field.password {
        return None;
    }

    Some(vec![
        Action::new(
            Do::Click(Place::Element(field.element_id)),
            "Selecionando a pesquisa",
        ),
        Action::new(
            Do::Type {
                text: query.to_owned(),
                submit: false,
                clear: false,
            },
            "Digitando na pesquisa",
        ),
        click,
    ])
}

/// Adianta apenas uma pesquisa explícita, com destino e termo completos.
pub fn search_prefix(task: &str) -> Option<String> {
    let (original, folded) = phrase(task);
    let caps = SEARCH_PREFIX_RE.captures(&folded)?;
    let g1 = caps.get(1)?;
    let prefix = slice_by_fold_bytes(&original, &folded, 0, g1.end());
    let folded_prefix = texto::fold_atalhos(prefix);
    if let Some(opening) = OPEN.captures(&folded_prefix) {
        let target_ok = opening
            .name("target")
            .is_some_and(|m| WEB_FIRST.contains(&m.as_str()));
        if opening.name("q").is_none() || !target_ok {
            return None;
        }
    } else if COMPOUND.is_match(prefix)
        || !(SEARCH_SITE_FIRST.is_match(&folded_prefix)
            || SEARCH_SITE_LAST.is_match(&folded_prefix))
    {
        return None;
    }
    let step = resolve(prefix, Vec::new, Vec::new)?;
    if !matches!(step.first().map(|a| &a.what), Some(Do::OpenUrl(_))) {
        return None;
    }
    Some(prefix.to_owned())
}

pub fn asks_active_title(task: &str) -> bool {
    let (_, p) = phrase(task);
    matches!(
        p.as_str(),
        "qual a janela ativa"
            | "qual e a janela ativa"
            | "qual janela esta ativa"
            | "qual o titulo da janela atual"
            | "qual e o titulo da janela atual"
            | "qual e a janela atual"
            | "qual a janela atual"
    )
}
