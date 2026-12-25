use std::collections::HashMap;

/// Equivalente a `difflib.SequenceMatcher(None, a, b).ratio()` do Python 3.12,
/// incluindo a heurística `autojunk` (`b` com 200 caracteres ou mais) e desempates.
pub fn ratio(a: &str, b: &str) -> f64 {
    let seq_a: Vec<char> = a.chars().collect();
    let seq_b: Vec<char> = b.chars().collect();
    let la = seq_a.len();
    let lb = seq_b.len();
    let total = la + lb;
    if total == 0 {
        return 1.0;
    }

    let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
    for (idx, &ch) in seq_b.iter().enumerate() {
        b2j.entry(ch).or_default().push(idx);
    }

    if lb >= 200 {
        let ntest = lb / 100 + 1;
        b2j.retain(|_, idxs| idxs.len() <= ntest);
    }

    let mut prev_len = vec![0usize; lb];
    let mut curr_len = vec![0usize; lb];
    let mut tocados_prev: Vec<usize> = Vec::new();
    let mut tocados_curr: Vec<usize> = Vec::new();

    let mut queue: Vec<(usize, usize, usize, usize)> = vec![(0, la, 0, lb)];
    let mut matches: usize = 0;

    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = find_longest_match(
            &seq_a,
            &seq_b,
            &b2j,
            alo,
            ahi,
            blo,
            bhi,
            &mut prev_len,
            &mut curr_len,
            &mut tocados_prev,
            &mut tocados_curr,
        );
        if k > 0 {
            matches += k;
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
    }

    2.0 * (matches as f64) / (total as f64)
}

#[allow(clippy::too_many_arguments)]
fn find_longest_match(
    a: &[char],
    b: &[char],
    b2j: &HashMap<char, Vec<usize>>,
    alo: usize,
    ahi: usize,
    blo: usize,
    bhi: usize,
    prev_len: &mut Vec<usize>,
    curr_len: &mut Vec<usize>,
    tocados_prev: &mut Vec<usize>,
    tocados_curr: &mut Vec<usize>,
) -> (usize, usize, usize) {
    let mut besti = alo;
    let mut bestj = blo;
    let mut bestsize = 0usize;

    for (i, ch) in a.iter().enumerate().take(ahi).skip(alo) {
        if let Some(indices) = b2j.get(ch) {
            for &j in indices {
                if j < blo {
                    continue;
                }
                if j >= bhi {
                    break;
                }
                let k = if j > 0 { prev_len[j - 1] } else { 0 } + 1;
                curr_len[j] = k;
                tocados_curr.push(j);
                if k > bestsize {
                    besti = i + 1 - k;
                    bestj = j + 1 - k;
                    bestsize = k;
                }
            }
        }
        for &idx in tocados_prev.iter() {
            prev_len[idx] = 0;
        }
        tocados_prev.clear();
        std::mem::swap(prev_len, curr_len);
        std::mem::swap(tocados_prev, tocados_curr);
    }

    for &idx in tocados_prev.iter() {
        prev_len[idx] = 0;
    }
    tocados_prev.clear();

    // Estende para os dois lados (inclusive sobre elementos populares removidos de b2j).
    while besti > alo && bestj > blo && a[besti - 1] == b[bestj - 1] {
        besti -= 1;
        bestj -= 1;
        bestsize += 1;
    }
    while besti + bestsize < ahi
        && bestj + bestsize < bhi
        && a[besti + bestsize] == b[bestj + bestsize]
    {
        bestsize += 1;
    }

    (besti, bestj, bestsize)
}
