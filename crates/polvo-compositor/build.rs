//! Build do compositor:
//!
//! 1. Linka a libpam pelo soname (`-l:libpam.so.0`): a tela
//!    de bloqueio autentica via PAM (ver `src/pam.rs`, ADR
//!    0052), mas o build não deve exigir o pacote de
//!    desenvolvimento (`libpam0g-dev`, que só traz o symlink
//!    `libpam.so` e os headers — as declarações FFI vivem no
//!    `pam.rs`). A `libpam.so.0` existe em todo Debian: o
//!    próprio login depende dela.
//! 2. Decodifica a fonte do relógio da trava
//!    (`assets/fonts/PolvoClock.ttf.b64`, subset OFL de
//!    3,2 KB versionado em texto porque o push de snapshot
//!    do GitHub só aceita UTF-8) para
//!    `$OUT_DIR/PolvoClock.ttf`, que o `lock.rs` embute com
//!    `include_bytes!` — sem busca de caminho em runtime.

use std::path::PathBuf;

fn main() {
    println!("cargo:rustc-link-arg=-l:libpam.so.0");

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let b64_path = manifest.join("../../assets/fonts/PolvoClock.ttf.b64");
    println!("cargo:rerun-if-changed={}", b64_path.display());
    let encoded = std::fs::read_to_string(&b64_path)
        .unwrap_or_else(|e| panic!("fonte do relógio {}: {e}", b64_path.display()));
    let decoded = decode_base64(&encoded);
    assert!(
        decoded.starts_with(&[0, 1, 0, 0]) || decoded.starts_with(b"OTTO"),
        "PolvoClock.ttf.b64 não decodifica para uma fonte TTF/OTF"
    );
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("out dir")).join("PolvoClock.ttf");
    std::fs::write(&out, decoded).expect("escreve a fonte do relógio");
}

/// Base64 padrão (RFC 4648), ignorando espaços/quebras.
fn decode_base64(text: &str) -> Vec<u8> {
    fn value(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some((byte - b'A') as u32),
            b'a'..=b'z' => Some((byte - b'a' + 26) as u32),
            b'0'..=b'9' => Some((byte - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for byte in text.bytes() {
        if byte == b'=' {
            break;
        }
        let Some(v) = value(byte) else {
            continue;
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}
