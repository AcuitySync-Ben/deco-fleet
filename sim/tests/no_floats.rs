//! Design rule: no floating point anywhere in the simulation crate. This
//! test reads every source file in the crate and fails on a float type or
//! a float literal, including in comments and in this file.

use std::fs;
use std::path::Path;

fn scan(dir: &Path, bad: &mut Vec<String>) {
    let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    // Built from pieces so this file passes its own check.
    let types = [concat!("f", "32"), concat!("f", "64")];
    for path in entries {
        if path.is_dir() {
            scan(&path, bad);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        for (n, line) in text.lines().enumerate() {
            let b = line.as_bytes();
            let has_type = types.iter().any(|t| {
                line.match_indices(t).any(|(i, _)| {
                    let before = i.checked_sub(1).map(|j| b[j]);
                    let after = b.get(i + t.len()).copied();
                    let word = |c: Option<u8>| {
                        c.map_or(false, |c| c.is_ascii_alphanumeric() || c == b'_')
                    };
                    !word(before) && !word(after)
                })
            });
            // digit '.' digit, e.g. a literal like one-point-five.
            let has_literal = b.windows(3).enumerate().any(|(i, w)| {
                w[0].is_ascii_digit()
                    && w[1] == b'.'
                    && w[2].is_ascii_digit()
                    // allow version-like text inside words, e.g. "v1.2"
                    && !b[..i].iter().rev().take_while(|c| c.is_ascii_alphanumeric()).any(|c| c.is_ascii_alphabetic())
            });
            if has_type || has_literal {
                bad.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
            }
        }
    }
}

#[test]
fn no_floats_in_sim_crate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut bad = Vec::new();
    scan(&root.join("src"), &mut bad);
    scan(&root.join("tests"), &mut bad);
    assert!(bad.is_empty(), "floating point found in sim crate:\n{}", bad.join("\n"));
}
