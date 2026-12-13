//! Line diff between two versions of an app's HTML (for `/app-versions`).

use serde::Serialize;

/// Past this many lines on one side of the changed middle, the exact
/// diff (quadratic in time and memory) is skipped and the block is shown as
/// one removal followed by one addition.
const MAX_EXACT: usize = 3000;
const CONTEXT: usize = 3;

#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct Line {
    /// `' '` unchanged, `'-'` removed, `'+'` added, `'~'` a gap of unchanged lines.
    pub tag: char,
    pub text: String,
    /// 1-based line number in the old / new text, where the line exists there.
    pub old: Option<usize>,
    pub new: Option<usize>,
}

/// Lines added and removed going from `a` to `b`.
pub fn stats(a: &str, b: &str) -> (i64, i64) {
    let ops = ops(a, b);
    let added = ops.iter().filter(|l| l.tag == '+').count() as i64;
    let removed = ops.iter().filter(|l| l.tag == '-').count() as i64;
    (added, removed)
}

/// The changes from `a` to `b` with `CONTEXT` unchanged lines around each
/// one; longer unchanged stretches become a single `'~'` line.
pub fn unified(a: &str, b: &str) -> Vec<Line> {
    let all = ops(a, b);
    if all.iter().all(|l| l.tag == ' ') {
        return Vec::new();
    }
    let mut keep = vec![false; all.len()];
    for (i, l) in all.iter().enumerate() {
        if l.tag != ' ' {
            let from = i.saturating_sub(CONTEXT);
            let to = (i + CONTEXT + 1).min(all.len());
            keep[from..to].fill(true);
        }
    }
    let mut out = Vec::new();
    let mut skipped = 0usize;
    for (l, keep) in all.into_iter().zip(keep) {
        if keep {
            if skipped > 0 {
                out.push(gap(skipped));
                skipped = 0;
            }
            out.push(l);
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        out.push(gap(skipped));
    }
    out
}

fn gap(n: usize) -> Line {
    Line {
        tag: '~',
        text: format!("{n} unchanged line{}", if n == 1 { "" } else { "s" }),
        old: None,
        new: None,
    }
}

/// Every line of both texts, tagged unchanged / removed / added.
fn ops(a: &str, b: &str) -> Vec<Line> {
    let x: Vec<&str> = a.lines().collect();
    let y: Vec<&str> = b.lines().collect();
    let pre = x.iter().zip(&y).take_while(|(p, q)| p == q).count();
    let suf = x[pre..]
        .iter()
        .rev()
        .zip(y[pre..].iter().rev())
        .take_while(|(p, q)| p == q)
        .count();
    let (mx, my) = (&x[pre..x.len() - suf], &y[pre..y.len() - suf]);

    let mut out = Vec::with_capacity(x.len().max(y.len()));
    let (mut o, mut n) = (0usize, 0usize);
    let mut push = |tag: char, text: &str, o: &mut usize, n: &mut usize| {
        let (old, new) = match tag {
            ' ' => {
                *o += 1;
                *n += 1;
                (Some(*o), Some(*n))
            }
            '-' => {
                *o += 1;
                (Some(*o), None)
            }
            _ => {
                *n += 1;
                (None, Some(*n))
            }
        };
        out.push(Line {
            tag,
            text: text.to_string(),
            old,
            new,
        });
    };

    for t in &x[..pre] {
        push(' ', t, &mut o, &mut n);
    }
    if mx.len() > MAX_EXACT || my.len() > MAX_EXACT {
        for t in mx {
            push('-', t, &mut o, &mut n);
        }
        for t in my {
            push('+', t, &mut o, &mut n);
        }
    } else {
        // Longest common subsequence table over the changed middle.
        let w = my.len() + 1;
        let mut t = vec![0u32; (mx.len() + 1) * w];
        for i in (0..mx.len()).rev() {
            for j in (0..my.len()).rev() {
                t[i * w + j] = if mx[i] == my[j] {
                    t[(i + 1) * w + j + 1] + 1
                } else {
                    t[(i + 1) * w + j].max(t[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < mx.len() || j < my.len() {
            if i < mx.len() && j < my.len() && mx[i] == my[j] {
                push(' ', mx[i], &mut o, &mut n);
                i += 1;
                j += 1;
            } else if j >= my.len() || (i < mx.len() && t[(i + 1) * w + j] >= t[i * w + j + 1]) {
                push('-', mx[i], &mut o, &mut n);
                i += 1;
            } else {
                push('+', my[j], &mut o, &mut n);
                j += 1;
            }
        }
    }
    for t in &x[x.len() - suf..] {
        push(' ', t, &mut o, &mut n);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_numbers_changes() {
        let a = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj";
        let b = "a\nb\nc\nX\ne\nf\ng\nh\ni\nj\nk";
        assert_eq!(stats(a, b), (2, 1));
        let d = unified(a, b);
        let changed: Vec<_> = d.iter().filter(|l| l.tag == '-' || l.tag == '+').collect();
        assert_eq!(changed.len(), 3);
        assert_eq!(changed[0].text, "d");
        assert_eq!(changed[0].old, Some(4));
        assert_eq!(changed[1].new, Some(4));
        assert_eq!(stats("same", "same"), (0, 0));
        assert!(unified("same", "same").is_empty());
    }

    #[test]
    fn collapses_long_unchanged_stretches() {
        let a: String = (0..40).map(|i| format!("l{i}\n")).collect();
        let b = a.replace("l20\n", "changed\n");
        let d = unified(&a, &b);
        assert_eq!(d.iter().filter(|l| l.tag == '~').count(), 2);
        assert_eq!(d.len(), 2 + 2 * CONTEXT + 2);
    }
}
