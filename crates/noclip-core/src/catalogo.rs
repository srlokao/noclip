use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::expressao::Expressao;
use crate::semelhanca;
use crate::texto;

pub const UNINSTALLER_PATTERN: &str = r"\b(un ?install|desinstala)\w*|^(remove|remover) ";
pub const UNINSTALLER_EXE_PATTERN: &str = r"\\(unins\d*|uninst\w*)\.exe$";

#[allow(clippy::expect_used)]
static UNINSTALLER: LazyLock<Expressao> =
    LazyLock::new(|| Expressao::nova(UNINSTALLER_PATTERN).expect("expressão _UNINSTALLER"));

#[allow(clippy::expect_used)]
static UNINSTALLER_EXE: LazyLock<Expressao> = LazyLock::new(|| {
    // Em Python `$` casa também antes de `\n` final; `\n?\z` replica isso em Rust.
    Expressao::nova(r"(?i)\\(unins\d*|uninst\w*)\.exe\n?\z").expect("expressão _UNINSTALLER_EXE")
});

#[allow(clippy::expect_used)]
static EXT_EXE_LNK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\.(?:exe|lnk)\z").expect("expressão de extensão"));

/// Monta o catálogo de aplicativos preservando a ordem de inserção e descartando desinstaladores.
pub fn build_catalog(entries: &[(String, String)]) -> Vec<(String, String)> {
    let mut catalog = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (raw, target) in entries {
        let name = texto::clean_janelas(raw, 120);
        let key = texto::fold_janelas(&name);
        if !key.is_empty()
            && !seen.contains(&key)
            && !UNINSTALLER.is_match(&key)
            && !UNINSTALLER_EXE.is_match(target)
        {
            seen.insert(key);
            catalog.push((name, target.clone()));
        }
    }
    catalog
}

fn stem(target: &str) -> String {
    let tail = target.rsplit('\\').next().unwrap_or(target);
    let without_nl = tail.strip_suffix('\n').unwrap_or(tail);
    let stripped = EXT_EXE_LNK.replace(without_nl, "");
    texto::fold_janelas(&stripped)
}

fn pick_min<'a>(found: &[(&'a str, &'a str)]) -> Option<String> {
    let mut best: Option<(&'a str, usize, &'a str)> = None;
    for &(name, folded) in found {
        let len = folded.chars().count();
        let replace = match best {
            None => true,
            Some((_, best_len, best_folded)) => (len, folded) < (best_len, best_folded),
        };
        if replace {
            best = Some((name, len, folded));
        }
    }
    best.map(|(name, _, _)| name.to_owned())
}

/// Exato > nome do executável > prefixo > palavras > semelhança alta.
pub fn best_match(query: &str, catalog: &[(String, String)]) -> Option<String> {
    let wanted = texto::fold_janelas(query);
    if wanted.is_empty() {
        return None;
    }
    let names: Vec<(&str, String, &str)> = catalog
        .iter()
        .map(|(name, target)| (name.as_str(), texto::fold_janelas(name), target.as_str()))
        .collect();

    let wanted_len = wanted.chars().count();
    let wanted_words: Vec<&str> = wanted.split(' ').collect();

    // Camada 1: exato
    let tier1: Vec<(&str, &str)> = names
        .iter()
        .filter(|(_, f, _)| f == &wanted)
        .map(|(n, f, _)| (*n, f.as_str()))
        .collect();
    if !tier1.is_empty() {
        return pick_min(&tier1);
    }

    // Camada 2: nome do executável/atalho
    let tier2: Vec<(&str, &str)> = names
        .iter()
        .filter(|(_, _, target)| stem(target) == wanted)
        .map(|(n, f, _)| (*n, f.as_str()))
        .collect();
    if !tier2.is_empty() {
        return pick_min(&tier2);
    }

    // Camada 3: prefixo
    if wanted_len >= 3 {
        let tier3: Vec<(&str, &str)> = names
            .iter()
            .filter(|(_, f, _)| f.starts_with(&wanted))
            .map(|(n, f, _)| (*n, f.as_str()))
            .collect();
        if !tier3.is_empty() {
            return pick_min(&tier3);
        }
    }

    // Camada 4: todas as palavras
    if wanted_len >= 2 {
        let tier4: Vec<(&str, &str)> = names
            .iter()
            .filter(|(_, f, _)| wanted_words.iter().all(|w| f.split(' ').any(|fw| fw == *w)))
            .map(|(n, f, _)| (*n, f.as_str()))
            .collect();
        if !tier4.is_empty() {
            return pick_min(&tier4);
        }
    }

    if wanted_len < 4 {
        return None;
    }

    let mut best_score = 0.0f64;
    let mut best_name: Option<&str> = None;
    for (name, f, _) in &names {
        let score = semelhanca::ratio(&wanted, f);
        let replace = match best_name {
            None => true,
            Some(prev) => score > best_score || (score == best_score && *name > prev),
        };
        if replace {
            best_score = score;
            best_name = Some(*name);
        }
    }

    if best_score >= 0.82 {
        best_name.map(str::to_owned)
    } else {
        None
    }
}
