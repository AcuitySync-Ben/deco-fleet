//! Determinism suite, part (a): every committed record, replayed 100
//! times, gives identical hashes, and they equal the golden hashes.

use sim::{hex, Record};
use std::path::Path;

#[test]
fn committed_records_replay_identically_100_times() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../records");
    let golden = std::fs::read_to_string(dir.join("GOLDEN.txt")).expect("records/GOLDEN.txt");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("dfr"))
        .collect();
    paths.sort();
    assert!(paths.len() >= 4, "expected the committed records in {}", dir.display());
    for path in paths {
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        let record = Record::decode(&std::fs::read(&path).unwrap()).unwrap();
        let mut first_hashes = Vec::new();
        let first = record.replay(|t, h| first_hashes.push((t, *h))).unwrap();
        for n in 1..100 {
            let mut hashes = Vec::new();
            let again = record.replay(|t, h| hashes.push((t, *h))).unwrap();
            assert_eq!(again, first, "{name}: replay {} differs", n + 1);
            assert_eq!(hashes, first_hashes, "{name}: periodic hashes differ on replay {}", n + 1);
        }
        let want = format!(
            "{name} ticks={} final={} chain={}",
            first.ticks,
            hex(&first.final_hash),
            hex(&first.chain_digest)
        );
        assert!(
            golden.lines().any(|l| l.trim_end() == want),
            "{name}: not in GOLDEN.txt. got:\n{want}"
        );
    }
}
