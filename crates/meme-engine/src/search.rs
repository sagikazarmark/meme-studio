//! Lexical template search: instant, no model. Every query word must match a
//! word of the template (exactly, as a prefix, or with one typo); matches in
//! the name count most, then aliases, tags, when-to-use and meaning.

use crate::catalog::CatalogTemplate;
use crate::export::fold;

/// Lowercased, diacritics folded, split into words.
pub fn words(s: &str) -> Vec<String> {
    let folded: String = s
        .chars()
        .flat_map(fold)
        .flat_map(char::to_lowercase)
        .collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

struct Doc {
    /// (weight, words) per field.
    fields: Vec<(f32, Vec<String>)>,
}

/// A search index over a catalog's listed templates.
pub struct Index {
    docs: Vec<(usize, Doc)>,
}

fn within_one_edit(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let (mut i, mut j, mut edits) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        edits += 1;
        if edits > 1 {
            return false;
        }
        match a.len().cmp(&b.len()) {
            std::cmp::Ordering::Greater => i += 1,
            std::cmp::Ordering::Less => j += 1,
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
        }
    }
    edits + (a.len() - i) + (b.len() - j) <= 1
}

/// How well query word `q` matches word `w`: 3 exact, 2 prefix, 1 typo.
fn word_score(q: &str, w: &str) -> f32 {
    if q == w {
        3.0
    } else if w.starts_with(q) {
        2.0
    } else if q.chars().count() >= 4 {
        // A typo anywhere in the word, or in the typed prefix of it.
        let prefix: String = w.chars().take(q.chars().count()).collect();
        if within_one_edit(q, w) || within_one_edit(q, &prefix) {
            1.0
        } else {
            0.0
        }
    } else {
        0.0
    }
}

impl Index {
    /// Indexes the templates that are not hidden; results are positions in `templates`.
    pub fn new(templates: &[CatalogTemplate]) -> Self {
        let docs = templates
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.hidden)
            .map(|(i, t)| {
                let fields = vec![
                    (5.0, words(&t.name)),
                    (4.0, words(&t.aliases.join(" "))),
                    (3.0, words(&t.tags.join(" "))),
                    (1.5, words(&t.when_to_use)),
                    (1.0, words(&t.meaning)),
                    (0.5, words(&format!("{:?}", t.format))),
                ];
                (i, Doc { fields })
            })
            .collect();
        Self { docs }
    }

    /// Matching templates, best first. An empty query matches nothing.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let q = words(query);
        if q.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(f32, usize)> = self
            .docs
            .iter()
            .filter_map(|(i, d)| {
                let mut total = 0.0;
                for qw in &q {
                    let best = d
                        .fields
                        .iter()
                        .flat_map(|(weight, ws)| ws.iter().map(move |w| weight * word_score(qw, w)))
                        .fold(0.0, f32::max);
                    if best == 0.0 {
                        return None;
                    }
                    total += best;
                }
                Some((total, *i))
            })
            .collect();
        // Higher score first; the catalog order (popularity) breaks ties.
        hits.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        hits.into_iter().map(|(_, i)| i).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str, name: &str, tags: &[&str], meaning: &str) -> CatalogTemplate {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": name, "format": "reaction",
            "tags": tags, "popularity": 1, "meaning": meaning, "when_to_use": "",
            "size": [1, 1], "boxes": [], "links": {},
            "images": {"master": "", "editor": "", "thumb": "", "card": ""}
        }))
        .unwrap()
    }

    #[test]
    fn ranking() {
        let ts = vec![
            t(
                "drake",
                "Drake Hotline Bling",
                &["approval"],
                "Rejecting one thing, preferring another.",
            ),
            t(
                "cat",
                "Woman Yelling at Cat",
                &["argument"],
                "An angry accusation and a confused reply.",
            ),
            t(
                "dog",
                "Doge",
                &["wow"],
                "Much wow, very shiba; preferring nothing.",
            ),
        ];
        let idx = Index::new(&ts);
        assert_eq!(idx.search("drake"), [0]);
        assert_eq!(idx.search("Drak"), [0]); // prefix
        assert_eq!(idx.search("drakr"), [0]); // one typo
        assert_eq!(idx.search("yelling cat"), [1]); // every word must match
        assert_eq!(idx.search("prefer"), [0, 2]); // meaning, tie broken by order
        assert_eq!(idx.search("ÁPPROVAL"), [0]); // case and diacritics folded
        assert!(idx.search("zebra").is_empty());
        assert!(idx.search("  ").is_empty());
    }
}
