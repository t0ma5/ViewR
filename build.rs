//! Writes the Windows resources (manifest, icon, version) as a .res file by hand, so that the
//! build needs no resource compiler and no crates, and hands it to the linker.

#[path = "icon.rs"]
mod icon;

use std::{env, fs, path::Path};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

const NEUTRAL: u16 = 0;
const ENGLISH_US: u16 = 0x0409;

const ICON_SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 128];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // The format starts with an empty entry, which marks the file as 32-bit resources.
    let mut res = Vec::new();
    add(&mut res, 0, 0, 0, NEUTRAL, &[]);

    let mut group = Vec::new();
    put16(&mut group, &[0, 1, ICON_SIZES.len() as u16]);
    for (i, &size) in ICON_SIZES.iter().enumerate() {
        let id = i as u16 + 1;
        let image = icon_image(size);
        group.extend([size as u8, size as u8, 0, 0]);
        put16(&mut group, &[1, 32]);
        put32(&mut group, &[image.len() as u32]);
        put16(&mut group, &[id]);
        add(&mut res, RT_ICON, id, 0x1010, NEUTRAL, &image);
    }
    add(&mut res, RT_GROUP_ICON, 1, 0x1030, NEUTRAL, &group);
    add(&mut res, RT_VERSION, 1, 0x0030, ENGLISH_US, &version_info());
    add(&mut res, RT_MANIFEST, 1, 0x0030, ENGLISH_US, manifest().as_bytes());

    let path = Path::new(&env::var_os("OUT_DIR").unwrap()).join("viewr.res");
    fs::write(&path, res).expect("cannot write viewr.res");
    println!("cargo:rustc-link-arg-bins={}", path.display());
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // The manifest is in the .res file already.
        println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
    }
}

fn put16(out: &mut Vec<u8>, values: &[u16]) {
    values.iter().for_each(|v| out.extend(v.to_le_bytes()));
}

fn put32(out: &mut Vec<u8>, values: &[u32]) {
    values.iter().for_each(|v| out.extend(v.to_le_bytes()));
}

fn align4(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// Adds one resource: a 32-byte header with numeric type and name, then the data.
fn add(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, language: u16, data: &[u8]) {
    put32(res, &[data.len() as u32, 32]);
    put16(res, &[0xFFFF, kind, 0xFFFF, id]);
    put32(res, &[0]); // data version
    put16(res, &[flags, language]);
    put32(res, &[0, 0]); // version, characteristics
    res.extend(data);
    align4(res);
}

/// One icon image: BITMAPINFOHEADER, colour rows from the bottom up, then the AND mask.
fn icon_image(size: u32) -> Vec<u8> {
    let pixels = icon::draw(size);
    let mask_row = size.div_ceil(32) * 4;
    let mut out = Vec::new();
    // The height counts colour and mask together.
    put32(&mut out, &[40, size, size * 2]);
    put16(&mut out, &[1, 32]);
    put32(&mut out, &[0, size * size * 4 + mask_row * size, 0, 0, 0, 0]);
    for row in pixels.chunks_exact(size as usize * 4).rev() {
        out.extend(row);
    }
    // Mask bit 1 means transparent.
    for row in pixels.chunks_exact(size as usize * 4).rev() {
        let mut bits = vec![0u8; mask_row as usize];
        for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] == 0 {
                bits[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend(bits);
    }
    out
}

/// A block of the version resource: length, value length, type, key, value, children.
fn block(key: &str, value: &[u8], value_len: u16, is_text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    put16(&mut out, &[0, value_len, is_text as u16]);
    put16(&mut out, &wide(key));
    align4(&mut out);
    out.extend(value);
    for child in children {
        align4(&mut out);
        out.extend(child);
    }
    let len = out.len() as u16;
    out[..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(key: &str, value: &str) -> Vec<u8> {
    let value = wide(value);
    let mut bytes = Vec::new();
    put16(&mut bytes, &value);
    block(key, &bytes, value.len() as u16, true, &[])
}

/// Major, minor and patch from Cargo.toml.
fn version_parts() -> [u32; 3] {
    ["MAJOR", "MINOR", "PATCH"]
        .map(|part| env::var(format!("CARGO_PKG_VERSION_{part}")).unwrap().parse().unwrap())
}

fn version_info() -> Vec<u8> {
    let [major, minor, patch] = version_parts();
    let (high, low) = (major << 16 | minor, patch << 16);
    let mut fixed = Vec::new();
    put32(
        &mut fixed,
        &[
            0xFEEF04BD, // signature
            0x00010000, // structure version
            high, low, // file version
            high, low, // product version
            0x3F, 0, // flags mask, flags
            0x00040004, // Windows NT
            1, 0, // application
            0, 0, // date
        ],
    );
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let strings = [
        text("FileDescription", "ViewR"),
        text("FileVersion", &version),
        text("InternalName", "viewr"),
        text("OriginalFilename", "viewr.exe"),
        text("ProductName", "ViewR"),
        text("ProductVersion", &version),
    ];
    // 0409 is US English, 04B0 is UTF-16.
    let table = block("040904B0", &[], 0, true, &strings);
    let mut translation = Vec::new();
    put16(&mut translation, &[ENGLISH_US, 0x04B0]);
    let var = block("Translation", &translation, 4, false, &[]);
    block(
        "VS_VERSION_INFO",
        &fixed,
        fixed.len() as u16,
        false,
        &[
            block("StringFileInfo", &[], 0, true, &[table]),
            block("VarFileInfo", &[], 0, true, &[var]),
        ],
    )
}

fn manifest() -> String {
    let [major, minor, patch] = version_parts();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="ViewR" version="{major}.{minor}.{patch}.0"/>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <!-- Windows 10 and 11 -->
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#
    )
}
