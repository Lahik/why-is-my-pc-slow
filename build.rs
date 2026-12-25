//! Puts the icon, version details and Windows settings into the .exe.
//! It writes the object file itself, so no resource compiler has to be installed.

use std::{env, fs, path::Path};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
<requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
<dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
</windowsSettings></application></assembly>"#;

fn pad4(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect()
}

fn node(key: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![0; 6];
    v.extend(utf16(key));
    pad4(&mut v);
    v.extend(value);
    for c in children {
        pad4(&mut v);
        v.extend(c);
    }
    let len = v.len() as u16;
    let value_len = if text { value.len() / 2 } else { value.len() } as u16;
    v[0..2].copy_from_slice(&len.to_le_bytes());
    v[2..4].copy_from_slice(&value_len.to_le_bytes());
    v[4..6].copy_from_slice(&(text as u16).to_le_bytes());
    v
}

fn version_info() -> Vec<u8> {
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let n: Vec<u32> = version.split('.').map(|p| p.parse().unwrap()).collect();
    let (hi, lo) = (n[0] << 16 | n[1], n[2] << 16);
    let fixed: Vec<u8> = [0xFEEF04BD, 0x10000, hi, lo, hi, lo, 0x3F, 0, 0x40004, 1, 0, 0, 0]
        .iter()
        .flat_map(|v: &u32| v.to_le_bytes())
        .collect();
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "Lahik"),
        ("FileDescription", "Why Is My PC Slow"),
        ("FileVersion", &version),
        ("LegalCopyright", "MIT License"),
        ("OriginalFilename", "why-is-my-pc-slow.exe"),
        ("ProductName", "Why Is My PC Slow"),
        ("ProductVersion", &version),
    ]
    .iter()
    .map(|(k, v)| node(k, &utf16(v), true, &[]))
    .collect();
    let table = node("StringFileInfo", &[], true, &[node("040904b0", &[], true, &strings)]);
    let lang = node("VarFileInfo", &[], true, &[node("Translation", &[0x09, 0x04, 0xB0, 0x04], false, &[])]);
    node("VS_VERSION_INFO", &fixed, false, &[table, lang])
}

/// Resources as (type, id, data), sorted by type and id.
fn resources() -> Vec<(u32, u32, Vec<u8>)> {
    let ico = fs::read("icon.ico").expect("icon.ico");
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut group = ico[..6].to_vec();
    let mut out = Vec::new();
    for i in 0..count {
        let e = &ico[6 + i * 16..22 + i * 16];
        let size = u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize;
        let at = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
        out.push((3, i as u32 + 1, ico[at..at + size].to_vec()));
        group.extend(&e[..12]);
        group.extend((i as u16 + 1).to_le_bytes());
    }
    out.push((14, 1, group));
    out.push((16, 1, version_info()));
    out.push((24, 1, MANIFEST.as_bytes().to_vec()));
    out
}

fn object() -> Vec<u8> {
    let res = resources();
    let mut types: Vec<u32> = res.iter().map(|r| r.0).collect();
    types.dedup();
    // Layout: type table, id tables, language tables, data entries, data.
    let ids_at = 16 + 8 * types.len();
    let langs_at = ids_at + 16 * types.len() + 8 * res.len();
    let entries_at = langs_at + 24 * res.len();
    let data_at = entries_at + 16 * res.len();
    let table = |v: &mut Vec<u8>, n: usize| {
        v.extend([0; 14]);
        v.extend((n as u16).to_le_bytes());
    };
    let mut s: Vec<u8> = Vec::new();
    let put = |v: &mut Vec<u8>, n: u32| v.extend(n.to_le_bytes());
    const SUB: u32 = 0x8000_0000;

    table(&mut s, types.len());
    let mut at = ids_at;
    for t in &types {
        put(&mut s, *t);
        put(&mut s, at as u32 | SUB);
        at += 16 + 8 * res.iter().filter(|r| r.0 == *t).count();
    }
    let mut index = 0;
    for t in &types {
        let of_type: Vec<_> = res.iter().filter(|r| r.0 == *t).collect();
        table(&mut s, of_type.len());
        for r in of_type {
            put(&mut s, r.1);
            put(&mut s, (langs_at + 24 * index) as u32 | SUB);
            index += 1;
        }
    }
    for i in 0..res.len() {
        table(&mut s, 1);
        put(&mut s, 1033);
        put(&mut s, (entries_at + 16 * i) as u32);
    }
    let mut data = Vec::new();
    let mut relocations = Vec::new();
    for r in &res {
        relocations.push(s.len() as u32);
        put(&mut s, (data_at + data.len()) as u32);
        put(&mut s, r.2.len() as u32);
        put(&mut s, 0);
        put(&mut s, 0);
        data.extend(&r.2);
        while data.len() % 8 != 0 {
            data.push(0);
        }
    }
    s.extend(data);

    let raw_at = 20 + 40;
    let reloc_at = raw_at + s.len();
    let symbols_at = reloc_at + 10 * relocations.len();
    let mut o: Vec<u8> = Vec::new();
    o.extend(0x8664u16.to_le_bytes());
    o.extend(1u16.to_le_bytes());
    put(&mut o, 0);
    put(&mut o, symbols_at as u32);
    put(&mut o, 1);
    put(&mut o, 0);
    o.extend(b".rsrc\0\0\0");
    put(&mut o, 0);
    put(&mut o, 0);
    put(&mut o, s.len() as u32);
    put(&mut o, raw_at as u32);
    put(&mut o, reloc_at as u32);
    put(&mut o, 0);
    o.extend((relocations.len() as u16).to_le_bytes());
    o.extend(0u16.to_le_bytes());
    put(&mut o, 0x4030_0040); // readable, initialised data, 4-byte aligned
    o.extend(s);
    for r in relocations {
        put(&mut o, r);
        put(&mut o, 0);
        o.extend(3u16.to_le_bytes()); // address relative to the start of the image
    }
    o.extend(b".rsrc\0\0\0");
    put(&mut o, 0);
    o.extend(1u16.to_le_bytes());
    o.extend(0u16.to_le_bytes());
    o.extend([3, 0]);
    put(&mut o, 4); // empty string table
    o
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon.ico");
    let path = Path::new(&env::var("OUT_DIR").unwrap()).join("resources.o");
    fs::write(&path, object()).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
