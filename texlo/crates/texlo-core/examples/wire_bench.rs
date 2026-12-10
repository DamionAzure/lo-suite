//! cargo run --release -p texlo-core --example wire_bench
//! Compares encode+decode of one `Changed` push: old JSON-lines vs binary.
use serde::{Deserialize, Serialize};
use std::hint::black_box;
use std::time::Instant;
use texlo_core::protocol::*;
use texlo_core::wire::*;

#[derive(Serialize, Deserialize)]
struct OldChanged { t: String, key: String, value: serde_json::Value, rev: u64, by: u64 }

fn time(label: &str, n: u32, mut f: impl FnMut()) -> f64 {
    for _ in 0..1000 { f(); }
    let t = Instant::now();
    for _ in 0..n { f(); }
    let ns = t.elapsed().as_nanos() as f64 / n as f64;
    println!("  {label:<34} {ns:>9.0} ns/msg");
    ns
}

fn main() {
    let n = 200_000;
    let json_val = serde_json::json!({"cursor":[12,40],"mode":"insert","sel":null,"name":"texlo"});

    println!("small push (JSON value, ~60 bytes):");
    let old = OldChanged { t: "changed".into(), key: "demo/state".into(), value: json_val.clone(), rev: 42, by: 3 };
    let line = serde_json::to_string(&old).unwrap();
    let new = ServerMsg::Changed { key: "demo/state".into(), value: Payload::json(&json_val), rev: 42, by: 3 };
    let frame = encode_server(&new).unwrap();
    println!("  wire size: old {} B, new {} B", line.len() + 1, frame.len());
    let a = time("old: json encode + decode", n, || {
        let s = serde_json::to_string(black_box(&old)).unwrap();
        black_box(serde_json::from_str::<OldChanged>(&s).unwrap());
    });
    let b = time("new: binary encode + decode", n, || {
        let f = encode_server(black_box(&new)).unwrap();
        let h = Header::decode(f[..HEADER_LEN].try_into().unwrap()).unwrap();
        black_box(decode_server(&h, &f[HEADER_LEN..]).unwrap());
    });
    println!("  -> {:.1}x faster", a / b);

    println!("\nhub fan-out to 8 subscribers (the hub's actual job):");
    let a = time("old: re-encode json per subscriber", n / 4, || {
        for _ in 0..8 { black_box(serde_json::to_string(black_box(&old)).unwrap()); }
    });
    let b = time("new: encode once, share frame", n / 4, || {
        let f = std::sync::Arc::new(encode_server(black_box(&new)).unwrap());
        for _ in 0..8 { black_box(std::sync::Arc::clone(&f)); }
    });
    println!("  -> {:.1}x faster", a / b);

    println!("\n64 KiB image-like blob:");
    let blob = vec![7u8; 64 * 1024];
    let arr = serde_json::to_string(&blob).unwrap(); // JSON's only no-dependency option
    println!("  wire size: JSON number array {} B, binary {} B", arr.len(), 64 + 10 + blob.len());
}
