//! Gives q-edit.exe its icon (number 1), the icon of project files (number 2), the version Windows shows, and a
//! manifest. Writes the resource file itself: the format is simple, the linker reads it for every processor, and
//! nobody needs a resource compiler.
use std::path::{Path, PathBuf};
use std::{env, fs};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls"
    version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
  </windowsSettings></application>
</assembly>"#;

const ICON: u16 = 3;
const ICON_GROUP: u16 = 14;
const VERSION: u16 = 16;
const MANIFEST_TYPE: u16 = 24;

fn main() {
    let assets = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets");
    let icons = ["q-edit.ico", "project.ico"].map(|f| assets.join(f));
    println!("cargo:rerun-if-changed=build.rs");
    icons.iter().for_each(|f| println!("cargo:rerun-if-changed={}", f.display()));
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let mut res = vec![];
    entry(&mut res, 0, 0, &[]);
    let mut next = 1;
    for (i, file) in icons.iter().enumerate() {
        icon(&mut res, i as u16 + 1, &mut next, file);
    }
    entry(&mut res, VERSION, 1, &version());
    entry(&mut res, MANIFEST_TYPE, 1, MANIFEST.as_bytes());
    let file = PathBuf::from(env::var("OUT_DIR").unwrap()).join("q-edit.res");
    fs::write(&file, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", file.display());
}

fn pad(b: &mut Vec<u8>) {
    b.resize(b.len().next_multiple_of(4), 0);
}

fn words(b: &mut Vec<u8>, words: &[u16]) {
    b.extend(words.iter().flat_map(|w| w.to_le_bytes()));
}

fn entry(res: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    // kind and name as numbers, data version, memory flags (movable, pure), language (US English), two more versions
    let (flags, language) = if kind == 0 { (0, 0) } else { (0x30, 0x409) };
    words(res, &[0xFFFF, kind, 0xFFFF, name, 0, 0, flags, language, 0, 0, 0, 0]);
    res.extend(data);
    pad(res);
}

/// The pictures of an .ico file as single resources, and the group that lists them.
fn icon(res: &mut Vec<u8>, name: u16, next: &mut u16, file: &Path) {
    let ico = fs::read(file).unwrap();
    let number = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
    let mut group = ico[..6].to_vec();
    for i in 0..u16::from_le_bytes([ico[4], ico[5]]) as usize {
        let e = 6 + i * 16;
        entry(res, ICON, *next, &ico[number(e + 12)..][..number(e + 8)]);
        group.extend(&ico[e..e + 12]);
        words(&mut group, &[*next]);
        *next += 1;
    }
    entry(res, ICON_GROUP, name, &group);
}

/// A block of the version resource: length, length of the value, whether that is text, name, value, blocks inside.
fn block(name: &str, value: &[u8], text: bool, inside: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![];
    words(&mut b, &[0, (value.len() / if text { 2 } else { 1 }) as u16, text as u16]);
    words(&mut b, &wide(name));
    pad(&mut b);
    b.extend(value);
    for i in inside {
        pad(&mut b);
        b.extend(i);
    }
    let len = (b.len() as u16).to_le_bytes();
    b[..2].copy_from_slice(&len);
    b
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn version() -> Vec<u8> {
    let part = |name: &str| env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap().parse::<u16>().unwrap();
    let (major, minor, patch) = (part("MAJOR"), part("MINOR"), part("PATCH"));
    let mut fixed = vec![];
    // signature, version of the structure
    words(&mut fixed, &[0x04BD, 0xFEEF, 0, 1]);
    // of the file, of the product
    words(&mut fixed, &[minor, major, 0, patch, minor, major, 0, patch]);
    // which flags count, flags, for Windows NT, a program, no subtype, no date
    words(&mut fixed, &[0x3F, 0, 0, 0, 4, 4, 1, 0, 0, 0, 0, 0, 0, 0]);
    let number = env::var("CARGO_PKG_VERSION").unwrap();
    let text = |name: &str, value: &str| {
        let value: Vec<u8> = wide(value).iter().flat_map(|w| w.to_le_bytes()).collect();
        block(name, &value, true, &[])
    };
    let texts = [
        text("FileDescription", "q-edit"),
        text("FileVersion", &number),
        text("InternalName", "q-edit"),
        text("OriginalFilename", "q-edit.exe"),
        text("ProductName", "q-edit"),
        text("ProductVersion", &number),
    ];
    // US English, Unicode
    let table = block("040904B0", &[], true, &texts);
    let language = block("Translation", &[0x09, 0x04, 0xB0, 0x04], false, &[]);
    let (strings, vars) =
        (block("StringFileInfo", &[], true, &[table]), block("VarFileInfo", &[], true, &[language]));
    block("VS_VERSION_INFO", &fixed, false, &[strings, vars])
}
