//! Names close to one that does not exist, for messages that say what was meant.

/// How many letters have to be added, removed, changed or swapped with their
/// neighbour to get from `a` to `b`. Case does not count.
fn distance(a: &str, b: &str) -> usize {
    let letters = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<Vec<char>>();
    let (a, b) = (letters(a), letters(b));
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let change = last[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut best = change.min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row.push(best);
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

/// The `known` names that `name` may have been meant to be, the closest first:
/// those a few letters away, and those that it begins or that begin it.
pub fn closest<'a>(name: &str, known: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let letters = name.trim_start_matches('-').len();
    let far = (letters / 3).max(1);
    let mut found: Vec<(usize, &str)> = known
        .into_iter()
        .filter(|k| *k != name)
        .map(|k| (distance(name, k), k))
        .filter(|(d, k)| *d <= far || letters > 2 && (k.starts_with(name) || k.len() > 3 && name.starts_with(k)))
        .collect();
    found.sort();
    found.dedup();
    found.into_iter().map(|(_, k)| k).collect()
}
